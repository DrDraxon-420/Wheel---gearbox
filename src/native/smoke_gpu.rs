//! The tyre smoke on the graphics card: Direct3D 12 compute work recorded into the list the picture is being upscaled
//! on. It reads the game's colour and depth, changes neither, and gives back a colour picture of its own with the
//! smoke in it. Any card with shader model 6 runs it; the shaders are `smoke/smoke.hlsl`, compiled beforehand.

use std::mem::ManuallyDrop;

use windows::core::Result;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::smoke::{Frame, NX, NZ};

#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Advect,
    Diverge,
    Clear,
    Jacobi,
    Project,
    Carry,
    Bricks,
    Noise,
    Ambient,
    March,
    Compose,
}
const SHADERS: [&[u8]; 11] = [
    include_bytes!("../smoke/Advect.dxil"),
    include_bytes!("../smoke/Diverge.dxil"),
    include_bytes!("../smoke/Clear.dxil"),
    include_bytes!("../smoke/Jacobi.dxil"),
    include_bytes!("../smoke/Project.dxil"),
    include_bytes!("../smoke/Carry.dxil"),
    include_bytes!("../smoke/Bricks.dxil"),
    include_bytes!("../smoke/Noise.dxil"),
    include_bytes!("../smoke/Ambient.dxil"),
    include_bytes!("../smoke/March.dxil"),
    include_bytes!("../smoke/Compose.dxil"),
];

// The textures, by index.
const VEL: usize = 0;
const VEL_NEW: usize = 1;
const GAS: usize = 2; // and 3: read one, write the other, swap
const PRESS: usize = 4; // and 5
const DIV: usize = 6;
const BRICK: usize = 7;
const NOISE: usize = 8;
const AMBIENT: usize = 9; // and 10
const LOW: usize = 11;
const LOW_Z: usize = 12;
const OUT: usize = 13;
const TEXTURES: usize = 14;

/// Shader-read slots (t0..t11) and written ones (u0, u1).
const READS: usize = 12;
const WRITES: usize = 2;
/// Frames whose numbers and descriptors are kept apart: more than any game has under way at once.
const RING: usize = 16;
const PASSES_A_FRAME: usize = 40;
const BLOCK: usize = 512;
const PRESSURE_STEPS: usize = 14;
/// Pictures a replaced texture is kept for, until the card is surely done with it.
const KEEP: u32 = 32;

const READ: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_NON_PIXEL_SHADER_RESOURCE;
const WRITE: D3D12_RESOURCE_STATES = D3D12_RESOURCE_STATE_UNORDERED_ACCESS;

struct Texture {
    resource: ID3D12Resource,
    format: DXGI_FORMAT,
    deep: bool,
    state: D3D12_RESOURCE_STATES,
}

pub struct SmokeGpu {
    device: ID3D12Device,
    root: ID3D12RootSignature,
    passes: Vec<ID3D12PipelineState>,
    heap: ID3D12DescriptorHeap,
    step: usize,
    upload: ID3D12Resource,
    mapped: *mut u8,
    textures: Vec<Option<Texture>>,
    old: Vec<(u32, ID3D12Resource)>,
    low: [u32; 2],
    out: [u32; 2],
    gas: usize,
    press: usize,
    ambient: usize,
    noise_done: bool,
    ring: usize,
    used: usize,
    queries: ID3D12QueryHeap,
    readback: ID3D12Resource,
    times: *const u64,
    ticks_per_ms: f64,
    frames: u64,
}
// SAFETY: D3D12 devices and resources are free-threaded; the owner holds this behind a lock.
unsafe impl Send for SmokeGpu {}

fn heap_of(kind: D3D12_HEAP_TYPE) -> D3D12_HEAP_PROPERTIES {
    D3D12_HEAP_PROPERTIES { Type: kind, ..Default::default() }
}

fn buffer(device: &ID3D12Device, kind: D3D12_HEAP_TYPE, state: D3D12_RESOURCE_STATES, size: usize) -> Result<ID3D12Resource> {
    let desc = D3D12_RESOURCE_DESC {
        Dimension: D3D12_RESOURCE_DIMENSION_BUFFER,
        Width: size as u64,
        Height: 1,
        DepthOrArraySize: 1,
        MipLevels: 1,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Layout: D3D12_TEXTURE_LAYOUT_ROW_MAJOR,
        ..Default::default()
    };
    let mut made = None;
    // SAFETY: complete descriptions and our own out pointer.
    unsafe { device.CreateCommittedResource(&heap_of(kind), D3D12_HEAP_FLAG_NONE, &desc, state, None, &mut made)? };
    made.ok_or_else(windows::core::Error::empty)
}

fn texture(device: &ID3D12Device, format: DXGI_FORMAT, size: [u32; 3]) -> Result<Texture> {
    let deep = size[2] > 0;
    let desc = D3D12_RESOURCE_DESC {
        Dimension: if deep { D3D12_RESOURCE_DIMENSION_TEXTURE3D } else { D3D12_RESOURCE_DIMENSION_TEXTURE2D },
        Width: u64::from(size[0]),
        Height: size[1],
        DepthOrArraySize: size[2].max(1) as u16,
        MipLevels: 1,
        Format: format,
        SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
        Flags: D3D12_RESOURCE_FLAG_ALLOW_UNORDERED_ACCESS,
        ..Default::default()
    };
    let mut made = None;
    // SAFETY: as in `buffer`.
    unsafe { device.CreateCommittedResource(&heap_of(D3D12_HEAP_TYPE_DEFAULT), D3D12_HEAP_FLAG_NONE, &desc, WRITE, None, &mut made)? };
    Ok(Texture { resource: made.ok_or_else(windows::core::Error::empty)?, format, deep, state: WRITE })
}

/// The format a shader reads one of the game's textures in (depth and typeless ones cannot be read as they are).
pub fn readable(format: DXGI_FORMAT) -> DXGI_FORMAT {
    match format {
        DXGI_FORMAT_R32_TYPELESS | DXGI_FORMAT_D32_FLOAT => DXGI_FORMAT_R32_FLOAT,
        DXGI_FORMAT_R32G8X24_TYPELESS | DXGI_FORMAT_D32_FLOAT_S8X24_UINT => DXGI_FORMAT_R32_FLOAT_X8X24_TYPELESS,
        DXGI_FORMAT_R24G8_TYPELESS | DXGI_FORMAT_D24_UNORM_S8_UINT => DXGI_FORMAT_R24_UNORM_X8_TYPELESS,
        DXGI_FORMAT_R16_TYPELESS | DXGI_FORMAT_D16_UNORM => DXGI_FORMAT_R16_UNORM,
        DXGI_FORMAT_R16G16B16A16_TYPELESS => DXGI_FORMAT_R16G16B16A16_FLOAT,
        DXGI_FORMAT_R32G32B32A32_TYPELESS => DXGI_FORMAT_R32G32B32A32_FLOAT,
        DXGI_FORMAT_R10G10B10A2_TYPELESS => DXGI_FORMAT_R10G10B10A2_UNORM,
        DXGI_FORMAT_R8G8B8A8_TYPELESS => DXGI_FORMAT_R8G8B8A8_UNORM,
        DXGI_FORMAT_B8G8R8A8_TYPELESS => DXGI_FORMAT_B8G8R8A8_UNORM,
        other => other,
    }
}

fn root_signature(device: &ID3D12Device) -> Result<ID3D12RootSignature> {
    let range = |kind, count| D3D12_DESCRIPTOR_RANGE { RangeType: kind, NumDescriptors: count, ..Default::default() };
    let (reads, writes) = (range(D3D12_DESCRIPTOR_RANGE_TYPE_SRV, READS as u32), range(D3D12_DESCRIPTOR_RANGE_TYPE_UAV, WRITES as u32));
    let table = |r: &D3D12_DESCRIPTOR_RANGE| D3D12_ROOT_PARAMETER {
        ParameterType: D3D12_ROOT_PARAMETER_TYPE_DESCRIPTOR_TABLE,
        Anonymous: D3D12_ROOT_PARAMETER_0 { DescriptorTable: D3D12_ROOT_DESCRIPTOR_TABLE { NumDescriptorRanges: 1, pDescriptorRanges: r } },
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
    };
    let parameters = [
        D3D12_ROOT_PARAMETER {
            ParameterType: D3D12_ROOT_PARAMETER_TYPE_CBV,
            Anonymous: D3D12_ROOT_PARAMETER_0 { Descriptor: D3D12_ROOT_DESCRIPTOR { ShaderRegister: 0, RegisterSpace: 0 } },
            ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        },
        table(&reads),
        table(&writes),
    ];
    let sampler = D3D12_STATIC_SAMPLER_DESC {
        Filter: D3D12_FILTER_MIN_MAG_LINEAR_MIP_POINT,
        AddressU: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
        AddressV: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
        AddressW: D3D12_TEXTURE_ADDRESS_MODE_WRAP,
        MaxLOD: f32::MAX,
        ShaderVisibility: D3D12_SHADER_VISIBILITY_ALL,
        ..Default::default()
    };
    let desc = D3D12_ROOT_SIGNATURE_DESC {
        NumParameters: parameters.len() as u32,
        pParameters: parameters.as_ptr(),
        NumStaticSamplers: 1,
        pStaticSamplers: &sampler,
        Flags: D3D12_ROOT_SIGNATURE_FLAG_NONE,
    };
    let mut blob = None;
    // SAFETY: a complete description whose parts outlive the calls.
    unsafe {
        D3D12SerializeRootSignature(&desc, D3D_ROOT_SIGNATURE_VERSION_1, &mut blob, None)?;
        let blob = blob.ok_or_else(windows::core::Error::empty)?;
        device.CreateRootSignature(0, std::slice::from_raw_parts(blob.GetBufferPointer().cast(), blob.GetBufferSize()))
    }
}

impl SmokeGpu {
    /// Everything that does not depend on the picture's size. Takes a moment: not for the game's own threads.
    pub fn new(device: &ID3D12Device) -> Result<SmokeGpu> {
        let root = root_signature(device)?;
        // SAFETY: plain creation calls with complete descriptions.
        unsafe {
            let mut passes = Vec::with_capacity(SHADERS.len());
            for code in SHADERS {
                let desc = D3D12_COMPUTE_PIPELINE_STATE_DESC {
                    pRootSignature: ManuallyDrop::new(Some(root.clone())),
                    CS: D3D12_SHADER_BYTECODE { pShaderBytecode: code.as_ptr().cast(), BytecodeLength: code.len() },
                    ..Default::default()
                };
                let made = device.CreateComputePipelineState(&desc);
                drop(ManuallyDrop::into_inner(desc.pRootSignature));
                passes.push(made?);
            }
            let heap: ID3D12DescriptorHeap = device.CreateDescriptorHeap(&D3D12_DESCRIPTOR_HEAP_DESC {
                Type: D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV,
                NumDescriptors: (RING * PASSES_A_FRAME * (READS + WRITES)) as u32,
                Flags: D3D12_DESCRIPTOR_HEAP_FLAG_SHADER_VISIBLE,
                NodeMask: 0,
            })?;
            let step = device.GetDescriptorHandleIncrementSize(D3D12_DESCRIPTOR_HEAP_TYPE_CBV_SRV_UAV) as usize;
            let upload = buffer(device, D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ, RING * BLOCK)?;
            let mut mapped = std::ptr::null_mut();
            upload.Map(0, None, Some(&mut mapped))?;
            let mut queries = None;
            device.CreateQueryHeap(&D3D12_QUERY_HEAP_DESC { Type: D3D12_QUERY_HEAP_TYPE_TIMESTAMP, Count: 2 * RING as u32, NodeMask: 0 }, &mut queries)?;
            let readback = buffer(device, D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST, RING * 16)?;
            let mut times = std::ptr::null_mut();
            readback.Map(0, None, Some(&mut times))?;
            // Only to ask how fast the card's clock runs.
            let queue: ID3D12CommandQueue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() })?;
            let ticks_per_ms = queue.GetTimestampFrequency()? as f64 / 1000.0;

            let grid = [NX as u32, NX as u32, NZ as u32];
            let (four, two, one) = (DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16G16_FLOAT, DXGI_FORMAT_R16_FLOAT);
            let mut textures: Vec<Option<Texture>> = Vec::with_capacity(TEXTURES);
            for (format, size) in [
                (four, grid),
                (four, grid),
                (two, grid),
                (two, grid),
                (one, grid),
                (one, grid),
                (one, grid),
                (DXGI_FORMAT_R8_UNORM, grid.map(|n| n / 8)),
                (DXGI_FORMAT_R8G8B8A8_UNORM, [64; 3]),
                (DXGI_FORMAT_R32G32B32A32_FLOAT, [1, 1, 0]),
                (DXGI_FORMAT_R32G32B32A32_FLOAT, [1, 1, 0]),
            ] {
                textures.push(Some(texture(device, format, size)?));
            }
            textures.resize_with(TEXTURES, || None);
            Ok(SmokeGpu {
                device: device.clone(),
                root,
                passes,
                heap,
                step,
                upload,
                mapped: mapped.cast(),
                textures,
                old: Vec::new(),
                low: [0; 2],
                out: [0; 2],
                gas: GAS,
                press: PRESS,
                ambient: AMBIENT,
                noise_done: false,
                ring: 0,
                used: 0,
                queries: queries.ok_or_else(windows::core::Error::empty)?,
                readback,
                times: times.cast(),
                ticks_per_ms,
                frames: 0,
            })
        }
    }

    fn remake(&mut self, i: usize, format: DXGI_FORMAT, size: [u32; 2]) -> Result<()> {
        let made = texture(&self.device, format, [size[0], size[1], 0])?;
        if let Some(t) = self.textures[i].replace(made) {
            self.old.push((KEEP, t.resource));
        }
        Ok(())
    }

    /// Reads in the view order of the shaders' t0..t9.
    fn reads(&self) -> [usize; READS - 2] {
        [VEL, VEL_NEW, self.gas, self.press, DIV, BRICK, NOISE, self.ambient, LOW, LOW_Z]
    }

    fn view(&self, resource: Option<&ID3D12Resource>, format: DXGI_FORMAT, deep: bool, at: D3D12_CPU_DESCRIPTOR_HANDLE) {
        let mut desc = D3D12_SHADER_RESOURCE_VIEW_DESC { Format: format, Shader4ComponentMapping: D3D12_DEFAULT_SHADER_4_COMPONENT_MAPPING, ..Default::default() };
        if deep {
            desc.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE3D;
            desc.Anonymous.Texture3D = D3D12_TEX3D_SRV { MipLevels: 1, ..Default::default() };
        } else {
            desc.ViewDimension = D3D12_SRV_DIMENSION_TEXTURE2D;
            desc.Anonymous.Texture2D = D3D12_TEX2D_SRV { MipLevels: 1, ..Default::default() };
        }
        // SAFETY: a slot of our own heap that no recorded work still uses (the ring).
        unsafe { self.device.CreateShaderResourceView(resource, Some(&desc), at) };
    }

    /// One pass: the written textures into the writable state, every read one into the readable, then the work.
    fn run(&mut self, list: &ID3D12GraphicsCommandList, pass: Pass, scene: [&ID3D12Resource; 2], writes: &[usize], groups: [u32; 3]) {
        let reads = self.reads();
        let mut barriers: Vec<D3D12_RESOURCE_BARRIER> = Vec::with_capacity(TEXTURES);
        for i in 0..TEXTURES {
            let want = if writes.contains(&i) {
                WRITE
            } else if reads.contains(&i) {
                READ
            } else {
                continue;
            };
            let Some(t) = &mut self.textures[i] else { continue };
            if t.state != want {
                barriers.push(moved(&t.resource, t.state, want));
                t.state = want;
            }
        }
        let first = (self.ring * PASSES_A_FRAME + self.used) * (READS + WRITES);
        self.used += 1;
        // SAFETY: our own heap; `first` stays inside it (PASSES_A_FRAME bounds `used`, checked in `record`).
        unsafe {
            let (cpu, gpu) = (self.heap.GetCPUDescriptorHandleForHeapStart(), self.heap.GetGPUDescriptorHandleForHeapStart());
            let slot = |i: usize| D3D12_CPU_DESCRIPTOR_HANDLE { ptr: cpu.ptr + (first + i) * self.step };
            for (n, i) in reads.into_iter().enumerate() {
                // what a pass writes it cannot read: an empty view stands there
                match &self.textures[i] {
                    Some(t) => self.view((!writes.contains(&i)).then_some(&t.resource), t.format, t.deep, slot(n)),
                    None => self.view(None, DXGI_FORMAT_R16G16B16A16_FLOAT, false, slot(n)),
                }
            }
            for (n, r) in scene.into_iter().enumerate() {
                self.view(Some(r), readable(r.GetDesc().Format), false, slot(READS - 2 + n));
            }
            for n in 0..WRITES {
                let t = writes.get(n).and_then(|i| self.textures[*i].as_ref());
                let mut desc = D3D12_UNORDERED_ACCESS_VIEW_DESC { Format: t.map_or(DXGI_FORMAT_R32_FLOAT, |t| t.format), ..Default::default() };
                if t.is_some_and(|t| t.deep) {
                    desc.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE3D;
                    desc.Anonymous.Texture3D = D3D12_TEX3D_UAV { WSize: u32::MAX, ..Default::default() };
                } else {
                    desc.ViewDimension = D3D12_UAV_DIMENSION_TEXTURE2D;
                }
                self.device.CreateUnorderedAccessView(t.map(|t| &t.resource), None, Some(&desc), slot(READS + n));
            }
            if !barriers.is_empty() {
                list.ResourceBarrier(&barriers);
            }
            let table = |i: usize| D3D12_GPU_DESCRIPTOR_HANDLE { ptr: gpu.ptr + ((first + i) * self.step) as u64 };
            list.SetPipelineState(&self.passes[pass as usize]);
            list.SetComputeRootDescriptorTable(1, table(0));
            list.SetComputeRootDescriptorTable(2, table(READS));
            list.Dispatch(groups[0], groups[1], groups[2]);
        }
    }

    /// Records one picture's smoke. `color` and `depth` are the game's, in a state compute shaders read them in, and
    /// stay in it. The answer is a picture like `color` with the smoke in it, in the same readable state. Leaves the
    /// list with this pass's own heap, root signature and pipeline set.
    pub fn record(&mut self, list: &ID3D12GraphicsCommandList, color: &ID3D12Resource, depth: &ID3D12Resource, frame: &Frame) -> Result<ID3D12Resource> {
        self.old.retain_mut(|o| {
            o.0 -= 1;
            o.0 > 0
        });
        if self.low != frame.low {
            self.remake(LOW, DXGI_FORMAT_R16G16B16A16_FLOAT, frame.low)?;
            self.remake(LOW_Z, DXGI_FORMAT_R32_FLOAT, frame.low)?;
            self.low = frame.low;
        }
        // The colour texture's own size: with a changing render size only a part of it is the picture.
        // SAFETY: a live texture of the game's.
        let full = unsafe { color.GetDesc() };
        let full = [full.Width as u32, full.Height];
        if self.out != full {
            self.remake(OUT, DXGI_FORMAT_R16G16B16A16_FLOAT, full)?;
            self.out = full;
        }
        self.ring = (self.ring + 1) % RING;
        self.used = 0;
        self.frames += 1;
        let at = self.ring * BLOCK;
        const { assert!(std::mem::size_of::<Frame>() <= BLOCK) };
        // SAFETY: our mapped upload memory; a list and heap of the same device.
        unsafe {
            self.mapped.add(at).cast::<Frame>().write_unaligned(*frame);
            list.EndQuery(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, 2 * self.ring as u32);
            list.SetDescriptorHeaps(&[Some(self.heap.clone())]);
            list.SetComputeRootSignature(&self.root);
            list.SetComputeRootConstantBufferView(0, self.upload.GetGPUVirtualAddress() + at as u64);
        }
        let scene = [color, depth];
        let grid = [NX as u32 / 8, NX as u32 / 8, NZ as u32 / 8];
        if !self.noise_done {
            self.run(list, Pass::Noise, scene, &[NOISE], [16; 3]);
            self.noise_done = true;
        }
        if frame.dt > 0.0 || frame.reset != 0 {
            self.run(list, Pass::Advect, scene, &[VEL_NEW], grid);
            self.run(list, Pass::Diverge, scene, &[DIV], grid);
            let other = |i: usize, base: usize| if i == base { base + 1 } else { base };
            let next = other(self.press, PRESS);
            self.run(list, Pass::Clear, scene, &[next], grid);
            self.press = next;
            for _ in 0..PRESSURE_STEPS {
                let next = other(self.press, PRESS);
                self.run(list, Pass::Jacobi, scene, &[next], grid);
                self.press = next;
            }
            self.run(list, Pass::Project, scene, &[VEL], grid);
            let next = other(self.gas, GAS);
            self.run(list, Pass::Carry, scene, &[next], grid);
            self.gas = next;
            self.run(list, Pass::Bricks, scene, &[BRICK], [NX as u32 / 32, NX as u32 / 32, NZ as u32 / 32]);
        }
        let next = if self.ambient == AMBIENT { AMBIENT + 1 } else { AMBIENT };
        self.run(list, Pass::Ambient, scene, &[next], [1; 3]);
        self.ambient = next;
        self.run(list, Pass::March, scene, &[LOW, LOW_Z], [frame.low[0].div_ceil(8), frame.low[1].div_ceil(8), 1]);
        self.run(list, Pass::Compose, scene, &[OUT], [frame.render[0].div_ceil(8), frame.render[1].div_ceil(8), 1]);
        debug_assert!(self.used <= PASSES_A_FRAME);
        let out = self.textures[OUT].as_mut().ok_or_else(windows::core::Error::empty)?;
        // SAFETY: our own texture, query heap and buffer.
        unsafe {
            list.ResourceBarrier(&[moved(&out.resource, out.state, READ)]);
            list.EndQuery(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, 2 * self.ring as u32 + 1);
            list.ResolveQueryData(&self.queries, D3D12_QUERY_TYPE_TIMESTAMP, 2 * self.ring as u32, 2, &self.readback, self.ring as u64 * 16);
        }
        out.state = READ;
        Ok(out.resource.clone())
    }

    /// What the card spent on the smoke of a picture a few back, milliseconds.
    pub fn cost_ms(&self) -> Option<f64> {
        if self.frames < RING as u64 {
            return None;
        }
        let i = (self.ring + 1) % RING;
        // SAFETY: our mapped readback memory, written by the card some fifteen pictures ago.
        let (a, b) = unsafe { (self.times.add(2 * i).read_volatile(), self.times.add(2 * i + 1).read_volatile()) };
        (b > a && self.ticks_per_ms > 0.0).then(|| (b - a) as f64 / self.ticks_per_ms).filter(|ms| *ms < 1000.0)
    }
}

/// A move of a texture between two states. It borrows the texture's pointer without counting it (the texture outlives
/// the call it is used in).
fn moved(r: &ID3D12Resource, from: D3D12_RESOURCE_STATES, to: D3D12_RESOURCE_STATES) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_TRANSITION,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        Anonymous: D3D12_RESOURCE_BARRIER_0 {
            Transition: ManuallyDrop::new(D3D12_RESOURCE_TRANSITION_BARRIER {
                // SAFETY: a copy of the pointer, never released (ManuallyDrop).
                pResource: unsafe { std::mem::transmute_copy(r) },
                Subresource: D3D12_RESOURCE_BARRIER_ALL_SUBRESOURCES,
                StateBefore: from,
                StateAfter: to,
            }),
        },
    }
}

#[cfg(test)]
pub(super) mod tests {
    //! Runs the smoke on a real Direct3D 12 device with a made-up scene (a road, a box for a car) and looks at the
    //! picture that comes out. `cargo test --lib smoke_on_a_card -- --ignored --nocapture`; with SMOKE_PICTURES set to
    //! a folder it also writes the pictures there.
    use super::*;
    use crate::smoke::{self, Car, Smoke, Tyre, View, V3};
    use windows::core::Interface;
    use windows::Win32::Graphics::Direct3D::D3D_FEATURE_LEVEL_11_0;

    pub struct Rig {
        device: ID3D12Device,
        queue: ID3D12CommandQueue,
        allocator: ID3D12CommandAllocator,
        pub list: ID3D12GraphicsCommandList,
        fence: ID3D12Fence,
        done: u64,
    }

    impl Rig {
        pub fn new() -> Rig {
            unsafe {
                if std::env::var_os("SMOKE_CHECKED").is_some() {
                    let mut debug: Option<ID3D12Debug> = None;
                    if D3D12GetDebugInterface(&mut debug).is_ok() {
                        debug.unwrap().EnableDebugLayer();
                    }
                }
                let mut device: Option<ID3D12Device> = None;
                D3D12CreateDevice(None, D3D_FEATURE_LEVEL_11_0, &mut device).expect("a Direct3D 12 device");
                let device = device.unwrap();
                let queue = device.CreateCommandQueue(&D3D12_COMMAND_QUEUE_DESC { Type: D3D12_COMMAND_LIST_TYPE_DIRECT, ..Default::default() }).unwrap();
                let allocator: ID3D12CommandAllocator = device.CreateCommandAllocator(D3D12_COMMAND_LIST_TYPE_DIRECT).unwrap();
                let list = device.CreateCommandList(0, D3D12_COMMAND_LIST_TYPE_DIRECT, &allocator, None).unwrap();
                let fence = device.CreateFence(0, D3D12_FENCE_FLAG_NONE).unwrap();
                Rig { device, queue, allocator, list, fence, done: 0 }
            }
        }
        pub fn go(&mut self) {
            unsafe {
                self.list.Close().expect("the list is well formed");
                self.queue.ExecuteCommandLists(&[Some(self.list.cast().unwrap())]);
                self.done += 1;
                self.queue.Signal(&self.fence, self.done).unwrap();
                while self.fence.GetCompletedValue() < self.done {
                    std::thread::sleep(std::time::Duration::from_micros(200));
                }
                self.device.GetDeviceRemovedReason().expect("the device is still there");
                self.allocator.Reset().unwrap();
                self.list.Reset(&self.allocator, None).unwrap();
            }
        }
        fn copy(&mut self, tex: &ID3D12Resource, format: DXGI_FORMAT, size: [u32; 2], texel: u32, data: Option<&[f32]>) -> Vec<u8> {
            let pitch = (size[0] * texel).next_multiple_of(256);
            let bytes = (pitch * size[1]) as usize;
            let (kind, state) = if data.is_some() { (D3D12_HEAP_TYPE_UPLOAD, D3D12_RESOURCE_STATE_GENERIC_READ) } else { (D3D12_HEAP_TYPE_READBACK, D3D12_RESOURCE_STATE_COPY_DEST) };
            let buf = buffer(&self.device, kind, state, bytes).unwrap();
            let mut out = vec![0u8; bytes];
            unsafe {
                let mut p = std::ptr::null_mut();
                buf.Map(0, None, Some(&mut p)).unwrap();
                if let Some(d) = data {
                    let row = (size[0] * texel) as usize;
                    for y in 0..size[1] as usize {
                        std::ptr::copy_nonoverlapping(d.as_ptr().cast::<u8>().add(y * row), p.cast::<u8>().add(y * pitch as usize), row);
                    }
                }
                let side = |r: &ID3D12Resource| D3D12_TEXTURE_COPY_LOCATION { pResource: ManuallyDrop::new(Some(r.clone())), ..Default::default() };
                let mut b = side(&buf);
                b.Type = D3D12_TEXTURE_COPY_TYPE_PLACED_FOOTPRINT;
                b.Anonymous.PlacedFootprint = D3D12_PLACED_SUBRESOURCE_FOOTPRINT { Offset: 0, Footprint: D3D12_SUBRESOURCE_FOOTPRINT { Format: format, Width: size[0], Height: size[1], Depth: 1, RowPitch: pitch } };
                let mut t = side(tex);
                t.Type = D3D12_TEXTURE_COPY_TYPE_SUBRESOURCE_INDEX;
                if data.is_some() {
                    self.list.ResourceBarrier(&[moved(tex, WRITE, D3D12_RESOURCE_STATE_COPY_DEST)]);
                    self.list.CopyTextureRegion(&t, 0, 0, 0, &b, None);
                    self.list.ResourceBarrier(&[moved(tex, D3D12_RESOURCE_STATE_COPY_DEST, READ)]);
                } else {
                    self.list.ResourceBarrier(&[moved(tex, READ, D3D12_RESOURCE_STATE_COPY_SOURCE)]);
                    self.list.CopyTextureRegion(&b, 0, 0, 0, &t, None);
                    self.list.ResourceBarrier(&[moved(tex, D3D12_RESOURCE_STATE_COPY_SOURCE, READ)]);
                }
                self.go();
                if data.is_none() {
                    std::ptr::copy_nonoverlapping(p.cast::<u8>(), out.as_mut_ptr(), bytes);
                }
            }
            out
        }
    }

    fn half(h: u16) -> f32 {
        let (e, m) = (i32::from(h >> 10 & 31), f32::from(h & 1023));
        let v = if e == 0 { m / 1024.0 * 2f32.powi(-14) } else if e == 31 { f32::INFINITY } else { (1.0 + m / 1024.0) * 2f32.powi(e - 15) };
        if h >> 15 == 1 { -v } else { v }
    }

    /// The made-up scene: colour and depth of a road, a sky and the car as a dark box.
    fn scene(view: &View, car: &Car, size: [u32; 2]) -> (Vec<f32>, Vec<f32>) {
        let (mut color, mut depth) = (Vec::new(), Vec::new());
        for y in 0..size[1] {
            for x in 0..size[0] {
                let (u, v) = ((x as f32 + 0.5) / size[0] as f32 * 2.0 - 1.0, 1.0 - (y as f32 + 0.5) / size[1] as f32 * 2.0);
                let ray = smoke::add(view.fwd, smoke::add(smoke::mul(view.right, u * view.tan[0]), smoke::mul(view.up, v * view.tan[1])));
                let (mut t, mut c) = (5000.0f32, [0.35f32, 0.5, 0.8]);
                if ray[2] < -1e-4 {
                    let g = (car.ground() - view.at[2]) / ray[2];
                    let at = smoke::add(view.at, smoke::mul(ray, g));
                    let line = (at[0] - 4.0).abs() < 0.1 || ((at[0] + 4.0).abs() < 0.1 && at[1].rem_euclid(6.0) < 3.0);
                    (t, c) = (g, if line { [0.6; 3] } else if at[0].abs() > 60.0 { [0.09, 0.14, 0.05] } else { [0.13, 0.13, 0.135] });
                }
                let o = smoke::sub(view.at, smoke::add(car.at, [0.0, 0.0, 0.15]));
                let axes = [car.right, car.fwd, car.up];
                let ext = [car.half[0], car.half[1], car.half[2] + 0.15];
                let (mut n, mut f, mut face) = (0.0f32, 1e9f32, 0);
                for k in 0..3 {
                    let (p, d) = (smoke::dot(o, axes[k]), smoke::dot(ray, axes[k]));
                    let (a, b) = ((-ext[k] - p) / d, (ext[k] - p) / d);
                    if a.min(b) > n {
                        (n, face) = (a.min(b), k);
                    }
                    f = f.min(a.max(b));
                }
                if n < f && n < t && n > 0.0 {
                    (t, c) = (n, [[0.3, 0.02, 0.02], [0.22, 0.015, 0.015], [0.5, 0.05, 0.05]][face]);
                }
                color.extend([c[0], c[1], c[2], 1.0]);
                depth.push(view.depth[1] / t.min(5000.0) - view.depth[0]);
            }
        }
        (color, depth)
    }

    pub fn look(at: V3, to: V3) -> View {
        let norm = |v: V3| smoke::mul(v, 1.0 / smoke::len(v));
        let cross = |a: V3, b: V3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
        let fwd = norm(smoke::sub(to, at));
        let right = norm(cross(fwd, [0.0, 0.0, 1.0]));
        let up = cross(right, fwd);
        let row = |v: V3| [v[0], v[1], v[2], 0.0];
        smoke::view(&[row(right), row(up), row(smoke::mul(fwd, -1.0)), row(at)], [0.1, 5000.0, 50.0, 16.0 / 9.0], [5000.0, 0.1], 50f32.to_radians()).unwrap()
    }

    pub fn car(at: V3, heading: f32, vel: V3, side: f32, along: f32) -> Car {
        let (s, c) = heading.sin_cos();
        let (fwd, right) = ([-s, c, 0.0], [c, s, 0.0]);
        let place = |x: f32, y: f32| smoke::add(at, smoke::add(smoke::mul(right, x), smoke::add(smoke::mul(fwd, y), [0.0, 0.0, -0.6])));
        let front = Tyre { on_ground: true, radius: 0.33, ..Default::default() };
        let rear = Tyre { side, along, ..front };
        Car {
            at, right, fwd, up: [0.0, 0.0, 1.0], half: [0.9, 2.2, 0.4], vel, yaw: 0.0,
            contact: [place(-0.8, 1.35), place(0.8, 1.35), place(-0.8, -1.35), place(0.8, -1.35)],
            tyres: [front, front, rear, rear], ..Default::default()
        }
    }

    /// The made-up scene on the card: colour and depth, readable.
    pub fn textures(rig: &mut Rig, view: &View, car: &Car, size: [u32; 2]) -> (ID3D12Resource, ID3D12Resource) {
        let (sky, ground) = scene(view, car, size);
        let color = texture(&rig.device, DXGI_FORMAT_R32G32B32A32_FLOAT, [size[0], size[1], 0]).unwrap();
        let depth = texture(&rig.device, DXGI_FORMAT_R32_FLOAT, [size[0], size[1], 0]).unwrap();
        rig.copy(&color.resource, color.format, size, 16, Some(&sky));
        rig.copy(&depth.resource, depth.format, size, 4, Some(&ground));
        (color.resource, depth.resource)
    }

    /// Runs `seconds` of a drive and gives back the last picture with and without smoke, as linear colour.
    fn film(rig: &mut Rig, name: &str, seconds: f32, size: [u32; 2], drive: impl Fn(f32) -> Car, camera: impl Fn(&Car) -> View) -> (Vec<f32>, Vec<f32>) {
        let mut gpu = SmokeGpu::new(&rig.device).expect("the smoke's shaders and textures");
        let mut state = Smoke::default();
        let dt = 1.0 / 25.0;
        let low = size.map(|v| v / 2);
        let steps = (seconds / dt) as usize;
        let last = drive(steps as f32 * dt);
        let sky = scene(&camera(&last), &last, size).0;
        let (color, depth) = textures(rig, &camera(&last), &last, size);
        let mut out = None;
        for i in 0..=steps {
            let c = drive(i as f32 * dt);
            let v = camera(&c);
            if let Some(f) = state.frame(Some(c), &v, dt, 2, 1.0, size, low) {
                out = Some(gpu.record(&rig.list, &color, &depth, &f).unwrap());
                rig.go();
            }
        }
        println!("{name}: {steps} steps, the last cost {:?} ms on this device", gpu.cost_ms());
        let raw = rig.copy(&out.expect("smoke"), DXGI_FORMAT_R16G16B16A16_FLOAT, size, 8, None);
        let pitch = (size[0] * 8).next_multiple_of(256) as usize;
        let mut with = Vec::new();
        for y in 0..size[1] as usize {
            for x in 0..size[0] as usize * 4 {
                let at = y * pitch + x * 2;
                with.push(half(u16::from_le_bytes([raw[at], raw[at + 1]])));
            }
        }
        if let Some(dir) = std::env::var_os("SMOKE_PICTURES") {
            let mut ppm = format!("P6 {} {} 255\n", size[0], size[1]).into_bytes();
            ppm.extend(with.chunks(4).flat_map(|c| [c[0], c[1], c[2]]).map(|v| ((v / (1.0 + v * 0.35)).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8));
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), ppm).unwrap();
        }
        (with, sky)
    }

    fn changed(with: &[f32], without: &[f32]) -> f32 {
        let n = with.chunks(4).zip(without.chunks(4)).filter(|(a, b)| (0..3).any(|k| (a[k] - b[k]).abs() > 0.02 + 0.02 * b[k])).count();
        n as f32 / (with.len() / 4) as f32
    }

    #[test]
    #[ignore = "needs a graphics card (or a software one)"]
    fn smoke_on_a_card() {
        let mut rig = Rig::new();
        let size = [480, 270];
        // a burnout, far from the world's middle, as the game's map is
        let far = [3000.0, -1200.0, 30.6];
        let burn = |t: f32| car(far, 0.0, [0.0; 3], 0.0, if t > 0.1 { 14.0 } else { 0.0 });
        let behind = |c: &Car| look(smoke::add(c.at, [5.0, -8.0, 2.4]), smoke::add(c.at, [0.0, -0.5, 0.3]));
        let (with, without) = film(&mut rig, "burnout", 2.6, size, burn, behind);
        assert!(with.iter().all(|v| v.is_finite()));
        let share = changed(&with, &without);
        assert!((0.03..0.9).contains(&share), "the smoke covers {share} of the picture");
        // a drift round a circle at 15 m/s
        let drift = |t: f32| {
            let (r, w) = (22.0f32, 15.0 / 22.0f32);
            let a = t * w;
            let mut c = car([r * a.cos(), r * a.sin(), 0.6], a + 0.6, [-r * w * a.sin(), r * w * a.cos(), 0.0], if t > 0.2 { -8.0 } else { 0.0 }, 5.0);
            c.yaw = w;
            c
        };
        let chase = |c: &Car| look(smoke::add(c.at, smoke::add(smoke::mul(c.vel, -0.75), [0.0, 0.0, 3.6])), c.at);
        let (with, without) = film(&mut rig, "drift", 2.6, size, drift, chase);
        assert!(with.iter().all(|v| v.is_finite()));
        assert!(changed(&with, &without) > 0.05);
        let above = |c: &Car| look([0.0, -22.0, 30.0], [6.0, 6.0, c.ground()]);
        film(&mut rig, "drift-from-above", 3.4, size, drift, above);
    }
}
