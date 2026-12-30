//! The tyre smoke on the graphics card: Direct3D 12 compute work recorded into the list the picture is being upscaled
//! on. It reads the game's colour and depth, changes neither, and gives back a colour picture of its own with the
//! smoke in it. Any card with shader model 6 runs it; the shaders are `smoke/smoke.hlsl`, compiled beforehand.

use std::mem::ManuallyDrop;

use windows::core::Result;
use windows::Win32::Graphics::Direct3D12::*;
use windows::Win32::Graphics::Dxgi::Common::*;

use crate::smoke::{Frame, FINE, WIDE};

#[derive(Clone, Copy, PartialEq)]
enum Pass {
    Advect,
    Curl,
    Confine,
    Diverge,
    Red,
    Black,
    Project,
    Guess,
    Carry,
    Trail,
    FineBricks,
    WideBricks,
    Noise,
    Light,
    Ambient,
    March,
    Compose,
}
const SHADERS: [&[u8]; 17] = [
    include_bytes!("../smoke/Advect.dxil"),
    include_bytes!("../smoke/Curl.dxil"),
    include_bytes!("../smoke/Confine.dxil"),
    include_bytes!("../smoke/Diverge.dxil"),
    include_bytes!("../smoke/Red.dxil"),
    include_bytes!("../smoke/Black.dxil"),
    include_bytes!("../smoke/Project.dxil"),
    include_bytes!("../smoke/Guess.dxil"),
    include_bytes!("../smoke/Carry.dxil"),
    include_bytes!("../smoke/Trail.dxil"),
    include_bytes!("../smoke/FineBricks.dxil"),
    include_bytes!("../smoke/WideBricks.dxil"),
    include_bytes!("../smoke/Noise.dxil"),
    include_bytes!("../smoke/Light.dxil"),
    include_bytes!("../smoke/Ambient.dxil"),
    include_bytes!("../smoke/March.dxil"),
    include_bytes!("../smoke/Compose.dxil"),
];

// The textures, by index. Those with an "and": read one, write the other, swap.
const VEL: usize = 0; // and 1
const CURL: usize = 2;
const GAS: usize = 3; // and 4
const PRESS: usize = 5; // relaxed in place
const DIV: usize = 6;
const GUESS: usize = 7;
const TRAIL: usize = 8; // and 9
const FINE_BRICK: usize = 10;
const WIDE_BRICK: usize = 11;
const LIGHT: usize = 12;
const NOISE: usize = 13;
const AMBIENT: usize = 14; // and 15
const LOW: usize = 16;
const LOW_Z: usize = 17;
const DUST: usize = 18; // and 19: the trail's
const OUT: usize = 20;
const TEXTURES: usize = 21;

/// Shader-read slots (t0..t16) and written ones (u0, u1).
const READS: usize = 17;
const WRITES: usize = 2;
/// Frames whose numbers and descriptors are kept apart: more than any game has under way at once.
const RING: usize = 16;
const PASSES_A_FRAME: usize = 40;
const BLOCK: usize = 8192;
/// Each is a red and a black half; they start from the last picture's pressure, so a few do.
const PRESSURE_STEPS: usize = 7;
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
    vel: usize,
    gas: usize,
    trail: usize,
    dust: usize,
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

            let (fine, wide) = (FINE.map(|n| n as u32), WIDE.map(|n| n as u32));
            let (four, one) = (DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_R16_FLOAT);
            let mut textures: Vec<Option<Texture>> = Vec::with_capacity(TEXTURES);
            for (format, size) in [
                (four, fine),
                (four, fine),
                (four, fine),
                (four, fine),
                (four, fine),
                // read and written in one pass: the one format every card can do that with
                (DXGI_FORMAT_R32_FLOAT, fine),
                (one, fine),
                (four, fine),
                (four, wide),
                (four, wide),
                (DXGI_FORMAT_R8_UNORM, fine.map(|n| n / 8)),
                (DXGI_FORMAT_R8_UNORM, wide.map(|n| n / 8)),
                (one, fine.map(|n| n / 2)),
                (DXGI_FORMAT_R8G8B8A8_UNORM, [64; 3]),
                (DXGI_FORMAT_R32G32B32A32_FLOAT, [2, 1, 0]),
                (DXGI_FORMAT_R32G32B32A32_FLOAT, [2, 1, 0]),
            ] {
                textures.push(Some(texture(device, format, size)?));
            }
            textures.resize_with(TEXTURES, || None);
            for i in [DUST, DUST + 1] {
                textures[i] = Some(texture(device, one, wide)?);
            }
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
                vel: VEL,
                gas: GAS,
                trail: TRAIL,
                dust: DUST,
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

    /// Reads in the view order of the shaders' t0..t14.
    fn reads(&self) -> [usize; READS - 2] {
        [self.vel, CURL, self.gas, PRESS, DIV, GUESS, self.trail, FINE_BRICK, WIDE_BRICK, LIGHT, NOISE, self.ambient, LOW, LOW_Z, self.dust]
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
            } else if want == WRITE {
                // written by the pass before too: that has to be done first
                barriers.push(settled(&t.resource));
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
        let groups = |cells: [i32; 3], by: i32| cells.map(|n| (n / by) as u32);
        let other = |i: usize, base: usize| if i == base { base + 1 } else { base };
        let (fine, wide) = (groups(FINE, 8), groups(WIDE, 8));
        if !self.noise_done {
            self.run(list, Pass::Noise, scene, &[NOISE], [16; 3]);
            self.noise_done = true;
        }
        if frame.dt > 0.0 || frame.reset != 0 {
            // the air: carried along, its whirls kept, and nothing piling up or going through things
            let next = other(self.vel, VEL);
            self.run(list, Pass::Advect, scene, &[next], fine);
            self.vel = next;
            self.run(list, Pass::Curl, scene, &[CURL], fine);
            let next = other(self.vel, VEL);
            self.run(list, Pass::Confine, scene, &[next], fine);
            self.vel = next;
            self.run(list, Pass::Diverge, scene, &[DIV, PRESS], fine);
            for _ in 0..PRESSURE_STEPS {
                // (they write only the second; the first is any texture they do not read)
                self.run(list, Pass::Red, scene, &[CURL, PRESS], [fine[0] / 2, fine[1], fine[2]]);
                self.run(list, Pass::Black, scene, &[CURL, PRESS], [fine[0] / 2, fine[1], fine[2]]);
            }
            let next = other(self.vel, VEL);
            self.run(list, Pass::Project, scene, &[next], fine);
            self.vel = next;
            // the smoke in it, then the trail further out
            self.run(list, Pass::Guess, scene, &[GUESS], fine);
            let next = other(self.gas, GAS);
            self.run(list, Pass::Carry, scene, &[next], fine);
            self.gas = next;
            let next = other(self.trail, TRAIL);
            let dust = other(self.dust, DUST);
            self.run(list, Pass::Trail, scene, &[next, dust], wide);
            (self.trail, self.dust) = (next, dust);
            self.run(list, Pass::FineBricks, scene, &[FINE_BRICK], groups(FINE, 32));
            self.run(list, Pass::WideBricks, scene, &[WIDE_BRICK], groups(WIDE, 32));
            self.run(list, Pass::Light, scene, &[LIGHT], groups(FINE, 16));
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

fn settled(r: &ID3D12Resource) -> D3D12_RESOURCE_BARRIER {
    D3D12_RESOURCE_BARRIER {
        Type: D3D12_RESOURCE_BARRIER_TYPE_UAV,
        Flags: D3D12_RESOURCE_BARRIER_FLAG_NONE,
        // SAFETY: a copy of the pointer, never released (ManuallyDrop).
        Anonymous: D3D12_RESOURCE_BARRIER_0 { UAV: ManuallyDrop::new(D3D12_RESOURCE_UAV_BARRIER { pResource: unsafe { std::mem::transmute_copy(r) } }) },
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
    use crate::smoke::{Around, Car, Smoke, View};
    use crate::smoke_scenes::{self as scenes, half, scene};
    pub use crate::smoke_scenes::{car, look};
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
    fn film(rig: &mut Rig, name: &str, seconds: f32, size: [u32; 2], around: &Around, drive: &dyn Fn(f32) -> Car, camera: &dyn Fn(&Car) -> View) -> (Vec<f32>, Vec<f32>) {
        let mut gpu = SmokeGpu::new(&rig.device).expect("the smoke's shaders and textures");
        let mut state = Smoke::default();
        let dt = 1.0 / 25.0;
        let steps = (seconds / dt) as usize;
        let last = drive(steps as f32 * dt);
        let sky = scene(&camera(&last), &last, size).0;
        let (color, depth) = textures(rig, &camera(&last), &last, size);
        let mut out = None;
        for i in 0..=steps {
            let c = drive(i as f32 * dt);
            let v = camera(&c);
            if let Some(f) = state.frame(Some(c), &v, dt, 2, 1.0, size, around) {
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

    #[test]
    #[ignore = "needs a graphics card (or a software one)"]
    fn smoke_on_a_card() {
        let mut rig = Rig::new();
        scenes::films(&mut |name, seconds, size, around, drive, camera| film(&mut rig, name, seconds, size, around, drive, camera));
    }
}
