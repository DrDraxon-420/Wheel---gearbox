//! The tyre smoke on the graphics card, for a loader that draws with Vulkan (WingVIn): the same shaders, textures and
//! passes as `native::smoke_gpu` has for Direct3D 12, recorded into the command buffer the picture is being upscaled on.
//! A change to the passes there belongs here too.
//!
//! One thing differs: WingVIn gives its upscaler the picture it already chose, so the picture with the smoke in it is
//! copied back over the picture itself. Nothing but that picture is written.
//!
//! WingVIn keeps every picture in the GENERAL layout, and so does this. Only functions of Vulkan 1.0 are called.

use ash::vk;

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
    Pack,
}

/// Bytes at an address that can be read as words.
#[repr(C, align(4))]
struct Aligned<T: ?Sized>(T);
macro_rules! shaders {
    ($($name:literal),*) => {
        [$((concat!($name, "\0"), {
            const CODE: &Aligned<[u8]> = &Aligned(*include_bytes!(concat!("smoke/", $name, ".spv")));
            &CODE.0
        })),*]
    };
}
const SHADERS: [(&str, &[u8]); 18] = shaders!(
    "Advect", "Curl", "Confine", "Diverge", "Red", "Black", "Project", "Guess", "Carry", "Trail", "FineBricks", "WideBricks", "Noise", "Light", "Ambient", "March",
    "Compose", "Pack"
);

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
const PACKED: usize = 21; // only for a picture of 32 bits a pixel
const TEXTURES: usize = 22;

/// The textures the shaders read (t0 to t16) and write (u0, u1), and where `build-shaders.sh` puts them.
const READS: usize = 17;
const WRITES: usize = 2;
const FIRST_READ: u32 = 1;
const FIRST_WRITE: u32 = FIRST_READ + READS as u32;
const SAMPLER: u32 = FIRST_WRITE + WRITES as u32;
/// Pictures whose numbers and descriptors are kept apart: more than any game has under way at once.
const RING: usize = 16;
const PASSES_A_FRAME: usize = 40;
const BLOCK: usize = 8192;
/// Each is a red and a black half; they start from the last picture's pressure, so a few do.
const PRESSURE_STEPS: usize = 7;
/// Pictures a replaced texture is kept for, until the card is surely done with it.
const KEEP: u32 = 32;

const FOUR: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
const ONE: vk::Format = vk::Format::R16_SFLOAT;
/// What the card has to be able to write in a shader.
pub const WRITTEN: [vk::Format; 7] =
    [FOUR, ONE, vk::Format::R32_SFLOAT, vk::Format::R8_UNORM, vk::Format::R8G8B8A8_UNORM, vk::Format::R32G32B32A32_SFLOAT, vk::Format::R32_UINT];
/// And to read blended.
pub const BLENDED: [vk::Format; 4] = [FOUR, ONE, vk::Format::R8_UNORM, vk::Format::R8G8B8A8_UNORM];

/// What only the instance could say of the card.
#[derive(Clone, Copy)]
pub struct Card {
    pub memory: vk::PhysicalDeviceMemoryProperties,
    pub ns_per_tick: f32,
}

/// The game's picture and its depth, of the picture being drawn. Both in the GENERAL layout.
#[derive(Clone, Copy)]
pub struct Given {
    pub color: vk::Image,
    pub color_format: vk::Format,
    /// The picture's own size: with a changing render size only a part of it is drawn.
    pub size: [u32; 2],
    pub depth: vk::Image,
    pub depth_format: vk::Format,
}

/// How [`Pass::Pack`] has to write a picture of this format; 0: it takes ours as it is. `None`: not one we know.
pub fn packing(format: vk::Format) -> Option<f32> {
    match format {
        FOUR => Some(0.0),
        vk::Format::B10G11R11_UFLOAT_PACK32 => Some(1.0),
        vk::Format::E5B9G9R9_UFLOAT_PACK32 => Some(2.0),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Texture {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
}

pub struct SmokeVk {
    dev: ash::Device,
    card: Card,
    sampler: vk::Sampler,
    set_layout: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    passes: Vec<vk::Pipeline>,
    pool: vk::DescriptorPool,
    sets: Vec<vk::DescriptorSet>,
    upload: (vk::Buffer, vk::DeviceMemory),
    mapped: *mut u8,
    textures: [Option<Texture>; TEXTURES],
    /// Made, but not yet put in their layout and emptied: that takes a command buffer.
    fresh: Vec<usize>,
    old: Vec<(u32, Texture)>,
    /// Views of the game's pictures, one pair for each place in the ring.
    views: [[vk::ImageView; 2]; RING],
    low: [u32; 2],
    out: [u32; 2],
    packed: [u32; 2],
    vel: usize,
    gas: usize,
    trail: usize,
    dust: usize,
    ambient: usize,
    noise_done: bool,
    ring: usize,
    used: usize,
    queries: vk::QueryPool,
    frames: u64,
}
// SAFETY: Vulkan's handles may go from thread to thread; the owner holds this behind a lock.
unsafe impl Send for SmokeVk {}

type Made<T> = Result<T, String>;
fn said(what: &'static str) -> impl Fn(vk::Result) -> String {
    move |e| format!("{what}: {e:?}")
}

fn colour() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::COLOR, base_mip_level: 0, level_count: 1, base_array_layer: 0, layer_count: 1 }
}

impl SmokeVk {
    /// Everything that does not depend on the picture's size. Takes a moment: not for the game's own threads.
    ///
    /// # Safety
    /// `dev` is a live device that stays alive, `card` is what its instance says of it, and its storage images may be
    /// read and written without naming a format. It can write [`WRITTEN`] and blend [`BLENDED`].
    pub unsafe fn new(dev: ash::Device, card: Card) -> Made<SmokeVk> {
        let mut me = SmokeVk {
            dev,
            card,
            sampler: vk::Sampler::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
            passes: Vec::with_capacity(SHADERS.len()),
            pool: vk::DescriptorPool::null(),
            sets: Vec::new(),
            upload: Default::default(),
            mapped: std::ptr::null_mut(),
            textures: [None; TEXTURES],
            fresh: Vec::new(),
            old: Vec::new(),
            views: Default::default(),
            low: [0; 2],
            out: [0; 2],
            packed: [0; 2],
            vel: VEL,
            gas: GAS,
            trail: TRAIL,
            dust: DUST,
            ambient: AMBIENT,
            noise_done: false,
            ring: 0,
            used: 0,
            queries: vk::QueryPool::null(),
            frames: 0,
        };
        // SAFETY: the caller's promise. What is made before something fails is given back when `me` goes.
        unsafe {
            me.programs()?;
            me.room()?;
        }
        let (fine, wide) = (FINE.map(|n| n as u32), WIDE.map(|n| n as u32));
        for (i, format, size) in [
            (VEL, FOUR, fine),
            (VEL + 1, FOUR, fine),
            (CURL, FOUR, fine),
            (GAS, FOUR, fine),
            (GAS + 1, FOUR, fine),
            (PRESS, vk::Format::R32_SFLOAT, fine),
            (DIV, ONE, fine),
            (GUESS, FOUR, fine),
            (TRAIL, FOUR, wide),
            (TRAIL + 1, FOUR, wide),
            (FINE_BRICK, vk::Format::R8_UNORM, fine.map(|n| n / 8)),
            (WIDE_BRICK, vk::Format::R8_UNORM, wide.map(|n| n / 8)),
            (LIGHT, ONE, fine.map(|n| n / 2)),
            (NOISE, vk::Format::R8G8B8A8_UNORM, [64; 3]),
            (AMBIENT, vk::Format::R32G32B32A32_SFLOAT, [2, 1, 0]),
            (AMBIENT + 1, vk::Format::R32G32B32A32_SFLOAT, [2, 1, 0]),
            (DUST, ONE, wide),
            (DUST + 1, ONE, wide),
        ] {
            // SAFETY: as above.
            unsafe { me.remake(i, format, size)? };
        }
        Ok(me)
    }

    unsafe fn programs(&mut self) -> Made<()> {
        // SAFETY: complete descriptions whose parts outlive the calls.
        unsafe {
            let dev = &self.dev;
            let wrap = vk::SamplerAddressMode::REPEAT;
            let sampler = vk::SamplerCreateInfo::default()
                .mag_filter(vk::Filter::LINEAR)
                .min_filter(vk::Filter::LINEAR)
                .mipmap_mode(vk::SamplerMipmapMode::NEAREST)
                .address_mode_u(wrap)
                .address_mode_v(wrap)
                .address_mode_w(wrap)
                .max_lod(vk::LOD_CLAMP_NONE);
            self.sampler = dev.create_sampler(&sampler, None).map_err(said("the sampler"))?;
            let samplers = [self.sampler];
            let one = |binding, kind| vk::DescriptorSetLayoutBinding::default().binding(binding).descriptor_type(kind).descriptor_count(1).stage_flags(vk::ShaderStageFlags::COMPUTE);
            let mut bindings = vec![one(0, vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC)];
            bindings.extend((FIRST_READ..FIRST_WRITE).map(|b| one(b, vk::DescriptorType::SAMPLED_IMAGE)));
            bindings.extend((FIRST_WRITE..SAMPLER).map(|b| one(b, vk::DescriptorType::STORAGE_IMAGE)));
            bindings.push(one(SAMPLER, vk::DescriptorType::SAMPLER).immutable_samplers(&samplers));
            self.set_layout = dev.create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&bindings), None).map_err(said("the bindings"))?;
            let layouts = [self.set_layout];
            self.layout = dev.create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&layouts), None).map_err(said("the pipeline layout"))?;
            for (name, code) in SHADERS {
                let words = std::slice::from_raw_parts(code.as_ptr().cast::<u32>(), code.len() / 4);
                let module = dev.create_shader_module(&vk::ShaderModuleCreateInfo::default().code(words), None).map_err(said("a shader"))?;
                let entry = std::ffi::CStr::from_bytes_with_nul_unchecked(name.as_bytes());
                let stage = vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::COMPUTE).module(module).name(entry);
                let info = [vk::ComputePipelineCreateInfo::default().stage(stage).layout(self.layout)];
                let made = dev.create_compute_pipelines(vk::PipelineCache::null(), &info, None);
                dev.destroy_shader_module(module, None);
                self.passes.push(made.map_err(|(_, e)| format!("the shader {}: {e:?}", name.trim_end_matches('\0')))?[0]);
            }
        }
        Ok(())
    }

    /// The numbers, the descriptors and the clock.
    unsafe fn room(&mut self) -> Made<()> {
        // SAFETY: as in `programs`.
        unsafe {
            let count = (RING * PASSES_A_FRAME) as u32;
            let size = |ty, n: usize| vk::DescriptorPoolSize { ty, descriptor_count: count * n as u32 };
            let sizes = [
                size(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC, 1),
                size(vk::DescriptorType::SAMPLED_IMAGE, READS),
                size(vk::DescriptorType::STORAGE_IMAGE, WRITES),
                size(vk::DescriptorType::SAMPLER, 1),
            ];
            self.pool = self.dev.create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().max_sets(count).pool_sizes(&sizes), None).map_err(said("the descriptors"))?;
            let layouts = vec![self.set_layout; count as usize];
            self.sets = self.dev.allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.pool).set_layouts(&layouts)).map_err(said("the descriptors"))?;
            let info = vk::BufferCreateInfo::default().size((RING * BLOCK) as u64).usage(vk::BufferUsageFlags::UNIFORM_BUFFER);
            self.upload.0 = self.dev.create_buffer(&info, None).map_err(said("the numbers' buffer"))?;
            let need = self.dev.get_buffer_memory_requirements(self.upload.0);
            self.upload.1 = self.memory(need, vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT)?;
            self.dev.bind_buffer_memory(self.upload.0, self.upload.1, 0).map_err(said("the numbers' buffer"))?;
            self.mapped = self.dev.map_memory(self.upload.1, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).map_err(said("the numbers' buffer"))?.cast();
            let clock = vk::QueryPoolCreateInfo::default().query_type(vk::QueryType::TIMESTAMP).query_count(2 * RING as u32);
            self.queries = self.dev.create_query_pool(&clock, None).map_err(said("the clock"))?;
        }
        Ok(())
    }

    unsafe fn memory(&self, need: vk::MemoryRequirements, wanted: vk::MemoryPropertyFlags) -> Made<vk::DeviceMemory> {
        let kinds = self.card.memory.memory_types_as_slice();
        let kind = kinds.iter().enumerate().position(|(i, k)| need.memory_type_bits >> i & 1 == 1 && k.property_flags.contains(wanted)).ok_or("the card has no memory of the kind needed")?;
        // SAFETY: a complete description.
        unsafe { self.dev.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(need.size).memory_type_index(kind as u32), None) }.map_err(said("no memory left on the card"))
    }

    /// Makes texture `i`; a third size of 0 is a flat one. The one that was there goes once the card is done with it.
    unsafe fn remake(&mut self, i: usize, format: vk::Format, size: [u32; 3]) -> Made<()> {
        let deep = size[2] > 0;
        let info = vk::ImageCreateInfo::default()
            .image_type(if deep { vk::ImageType::TYPE_3D } else { vk::ImageType::TYPE_2D })
            .format(format)
            .extent(vk::Extent3D { width: size[0], height: size[1], depth: size[2].max(1) })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::STORAGE | vk::ImageUsageFlags::TRANSFER_DST | vk::ImageUsageFlags::TRANSFER_SRC);
        // SAFETY: a complete description. What is made is in `t` at every step, so that nothing is lost when a step fails.
        unsafe {
            let mut t = Texture { image: self.dev.create_image(&info, None).map_err(said("a texture"))?, memory: vk::DeviceMemory::null(), view: vk::ImageView::null() };
            let mut rest = || {
                t.memory = self.memory(self.dev.get_image_memory_requirements(t.image), vk::MemoryPropertyFlags::DEVICE_LOCAL)?;
                self.dev.bind_image_memory(t.image, t.memory, 0).map_err(said("a texture's memory"))?;
                t.view = self.view(t.image, format, deep, vk::ImageAspectFlags::COLOR)?;
                Ok(())
            };
            let made: Made<()> = rest();
            if let Err(e) = made {
                self.give_back(t);
                return Err(e);
            }
            if let Some(before) = self.textures[i].replace(t) {
                self.old.push((KEEP, before));
            }
        }
        if !self.fresh.contains(&i) {
            self.fresh.push(i);
        }
        Ok(())
    }

    unsafe fn view(&self, image: vk::Image, format: vk::Format, deep: bool, aspect: vk::ImageAspectFlags) -> Made<vk::ImageView> {
        let info = vk::ImageViewCreateInfo::default()
            .image(image)
            .view_type(if deep { vk::ImageViewType::TYPE_3D } else { vk::ImageViewType::TYPE_2D })
            .format(format)
            .subresource_range(vk::ImageSubresourceRange { aspect_mask: aspect, ..colour() });
        // SAFETY: a live image of that format.
        unsafe { self.dev.create_image_view(&info, None) }.map_err(said("a view of a picture"))
    }

    unsafe fn give_back(&self, t: Texture) {
        // SAFETY: ours, and the card is done with it. Null ones are allowed.
        unsafe {
            self.dev.destroy_image_view(t.view, None);
            self.dev.destroy_image(t.image, None);
            self.dev.free_memory(t.memory, None);
        }
    }

    /// The textures in the order of the shaders' t0..t14.
    fn reads(&self) -> [usize; READS - 2] {
        [self.vel, CURL, self.gas, PRESS, DIV, GUESS, self.trail, FINE_BRICK, WIDE_BRICK, LIGHT, NOISE, self.ambient, LOW, LOW_Z, self.dust]
    }

    unsafe fn wait(&self, cmd: vk::CommandBuffer, from: (vk::PipelineStageFlags, vk::AccessFlags), to: (vk::PipelineStageFlags, vk::AccessFlags)) {
        let all = [vk::MemoryBarrier::default().src_access_mask(from.1).dst_access_mask(to.1)];
        // SAFETY: a command buffer that is being recorded, outside of a render pass.
        unsafe { self.dev.cmd_pipeline_barrier(cmd, from.0, to.0, vk::DependencyFlags::empty(), &all, &[], &[]) };
    }

    /// Puts what was made lately in its layout, empty.
    unsafe fn settle(&mut self, cmd: vk::CommandBuffer) {
        let images: Vec<vk::Image> = std::mem::take(&mut self.fresh).into_iter().filter_map(|i| self.textures[i]).map(|t| t.image).collect();
        if images.is_empty() {
            return;
        }
        let first: Vec<_> = images
            .iter()
            .map(|image| {
                vk::ImageMemoryBarrier::default()
                    .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(vk::ImageLayout::GENERAL)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .image(*image)
                    .subresource_range(colour())
            })
            .collect();
        // SAFETY: our own images, not used by the card before this.
        unsafe {
            self.dev.cmd_pipeline_barrier(cmd, vk::PipelineStageFlags::TOP_OF_PIPE, vk::PipelineStageFlags::TRANSFER, vk::DependencyFlags::empty(), &[], &[], &first);
            for image in images {
                self.dev.cmd_clear_color_image(cmd, image, vk::ImageLayout::GENERAL, &vk::ClearColorValue::default(), &[colour()]);
            }
            self.wait(cmd, (vk::PipelineStageFlags::TRANSFER, vk::AccessFlags::TRANSFER_WRITE), COMPUTE);
        }
    }

    /// One pass, after everything before it is done. `scene`: the picture and its depth, as the shaders see them.
    unsafe fn run(&mut self, cmd: vk::CommandBuffer, pass: Pass, scene: [(vk::ImageView, vk::ImageLayout); 2], writes: &[usize], groups: [u32; 3]) {
        let set = self.sets[self.ring * PASSES_A_FRAME + self.used];
        self.used += 1;
        let image = |view, image_layout| [vk::DescriptorImageInfo { sampler: vk::Sampler::null(), image_view: view, image_layout }];
        let mut views: Vec<(u32, vk::DescriptorType, [vk::DescriptorImageInfo; 1])> = Vec::with_capacity(READS + WRITES);
        for (n, i) in self.reads().into_iter().enumerate() {
            // what a pass writes it does not read: that place stays as it is, no shader looks at it
            if let Some(t) = self.textures[i].filter(|_| !writes.contains(&i)) {
                views.push((FIRST_READ + n as u32, vk::DescriptorType::SAMPLED_IMAGE, image(t.view, vk::ImageLayout::GENERAL)));
            }
        }
        for (n, (view, layout)) in scene.into_iter().enumerate() {
            views.push((FIRST_READ + (READS - 2 + n) as u32, vk::DescriptorType::SAMPLED_IMAGE, image(view, layout)));
        }
        for (n, i) in writes.iter().enumerate() {
            if let Some(t) = self.textures[*i] {
                views.push((FIRST_WRITE + n as u32, vk::DescriptorType::STORAGE_IMAGE, image(t.view, vk::ImageLayout::GENERAL)));
            }
        }
        let numbers = [vk::DescriptorBufferInfo { buffer: self.upload.0, offset: 0, range: std::mem::size_of::<Frame>() as u64 }];
        let mut all = vec![vk::WriteDescriptorSet::default().dst_set(set).dst_binding(0).descriptor_type(vk::DescriptorType::UNIFORM_BUFFER_DYNAMIC).buffer_info(&numbers)];
        all.extend(views.iter().map(|(at, kind, view)| vk::WriteDescriptorSet::default().dst_set(set).dst_binding(*at).descriptor_type(*kind).image_info(view)));
        // SAFETY: a set no recorded work still uses (the ring); live views; a command buffer that is being recorded.
        unsafe {
            self.dev.update_descriptor_sets(&all, &[]);
            self.wait(cmd, COMPUTE, COMPUTE);
            self.dev.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::COMPUTE, self.passes[pass as usize]);
            self.dev.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::COMPUTE, self.layout, 0, &[set], &[(self.ring * BLOCK) as u32]);
            self.dev.cmd_dispatch(cmd, groups[0], groups[1], groups[2]);
        }
    }

    /// Records one picture's smoke and puts it into the picture. Leaves its own pipeline and descriptors bound.
    ///
    /// # Safety
    /// `cmd` is being recorded on this device, outside of a render pass; everything recorded before it is waited for
    /// already. `given` tells the truth and its images live until the card is done with them.
    pub unsafe fn record(&mut self, cmd: vk::CommandBuffer, given: &Given, frame: &Frame) -> Made<()> {
        let packing = packing(given.color_format).ok_or_else(|| format!("a picture of Vulkan format {} is not known", given.color_format.as_raw()))?;
        let gone: Vec<Texture> = {
            self.old.iter_mut().for_each(|o| o.0 -= 1);
            let (gone, kept) = std::mem::take(&mut self.old).into_iter().partition(|o| o.0 == 0);
            self.old = kept;
            gone.into_iter().map(|o: (u32, Texture)| o.1).collect()
        };
        // SAFETY: the card finished with them long ago (KEEP).
        gone.into_iter().for_each(|t| unsafe { self.give_back(t) });
        // SAFETY: sizes of a live picture.
        unsafe {
            if self.low != frame.low {
                self.remake(LOW, FOUR, [frame.low[0], frame.low[1], 0])?;
                self.remake(LOW_Z, vk::Format::R32_SFLOAT, [frame.low[0], frame.low[1], 0])?;
                self.low = frame.low;
            }
            if self.out != given.size {
                self.remake(OUT, FOUR, [given.size[0], given.size[1], 0])?;
                self.out = given.size;
            }
            if packing > 0.0 && self.packed != given.size {
                self.remake(PACKED, vk::Format::R32_UINT, [given.size[0], given.size[1], 0])?;
                self.packed = given.size;
            }
        }
        self.ring = (self.ring + 1) % RING;
        self.used = 0;
        let general = vk::ImageLayout::GENERAL;
        let depth_aspect = if given.depth_format == vk::Format::R32_SFLOAT { vk::ImageAspectFlags::COLOR } else { vk::ImageAspectFlags::DEPTH };
        // SAFETY: the views at this place in the ring are of a picture the card finished long ago; the images are the
        // caller's promise.
        unsafe {
            for v in std::mem::take(&mut self.views[self.ring]) {
                self.dev.destroy_image_view(v, None);
            }
            self.views[self.ring][0] = self.view(given.color, given.color_format, false, vk::ImageAspectFlags::COLOR)?;
            self.views[self.ring][1] = self.view(given.depth, given.depth_format, false, depth_aspect)?;
        }
        self.frames += 1;
        let at = self.ring * BLOCK;
        const { assert!(std::mem::size_of::<Frame>() <= BLOCK) };
        let clock = 2 * self.ring as u32;
        // SAFETY: our mapped upload memory; the caller's command buffer.
        unsafe {
            self.mapped.add(at).cast::<Frame>().write_unaligned(Frame { spare: packing, ..*frame });
            self.settle(cmd);
            self.dev.cmd_reset_query_pool(cmd, self.queries, clock, 2);
            self.dev.cmd_write_timestamp(cmd, vk::PipelineStageFlags::TOP_OF_PIPE, self.queries, clock);
        }
        let scene = self.views[self.ring].map(|v| (v, general));
        let groups = |cells: [i32; 3], by: i32| cells.map(|n| (n / by) as u32);
        let other = |i: usize, base: usize| if i == base { base + 1 } else { base };
        let (fine, wide) = (groups(FINE, 8), groups(WIDE, 8));
        let picture = [frame.render[0].div_ceil(8), frame.render[1].div_ceil(8), 1];
        // SAFETY: the caller's command buffer; the textures are all there by now.
        unsafe {
            if !self.noise_done {
                self.run(cmd, Pass::Noise, scene, &[NOISE], [16; 3]);
                self.noise_done = true;
            }
            if frame.dt > 0.0 || frame.reset != 0 {
                // the air: carried along, its whirls kept, and nothing piling up or going through things
                let next = other(self.vel, VEL);
                self.run(cmd, Pass::Advect, scene, &[next], fine);
                self.vel = next;
                self.run(cmd, Pass::Curl, scene, &[CURL], fine);
                let next = other(self.vel, VEL);
                self.run(cmd, Pass::Confine, scene, &[next], fine);
                self.vel = next;
                self.run(cmd, Pass::Diverge, scene, &[DIV, PRESS], fine);
                for _ in 0..PRESSURE_STEPS {
                    // (they write only the second; the first is any texture they do not read)
                    self.run(cmd, Pass::Red, scene, &[CURL, PRESS], [fine[0] / 2, fine[1], fine[2]]);
                    self.run(cmd, Pass::Black, scene, &[CURL, PRESS], [fine[0] / 2, fine[1], fine[2]]);
                }
                let next = other(self.vel, VEL);
                self.run(cmd, Pass::Project, scene, &[next], fine);
                self.vel = next;
                // the smoke in it, then the trail further out
                self.run(cmd, Pass::Guess, scene, &[GUESS], fine);
                let next = other(self.gas, GAS);
                self.run(cmd, Pass::Carry, scene, &[next], fine);
                self.gas = next;
                let (next, dust) = (other(self.trail, TRAIL), other(self.dust, DUST));
                self.run(cmd, Pass::Trail, scene, &[next, dust], wide);
                (self.trail, self.dust) = (next, dust);
                self.run(cmd, Pass::FineBricks, scene, &[FINE_BRICK], groups(FINE, 32));
                self.run(cmd, Pass::WideBricks, scene, &[WIDE_BRICK], groups(WIDE, 32));
                self.run(cmd, Pass::Light, scene, &[LIGHT], groups(FINE, 16));
            }
            let next = other(self.ambient, AMBIENT);
            self.run(cmd, Pass::Ambient, scene, &[next], [1; 3]);
            self.ambient = next;
            self.run(cmd, Pass::March, scene, &[LOW, LOW_Z], [frame.low[0].div_ceil(8), frame.low[1].div_ceil(8), 1]);
            self.run(cmd, Pass::Compose, scene, &[OUT], picture);
            let mut done = OUT;
            if packing > 0.0 {
                let ours = self.textures[OUT].ok_or("no picture of our own")?;
                self.run(cmd, Pass::Pack, [(ours.view, general), scene[1]], &[PACKED], picture);
                done = PACKED;
            }
            debug_assert!(self.used <= PASSES_A_FRAME);
            // Over the game's own picture, only the part of it that is drawn.
            let from = self.textures[done].ok_or("no picture of our own")?;
            const COPY: (vk::PipelineStageFlags, vk::AccessFlags) =
                (vk::PipelineStageFlags::TRANSFER, vk::AccessFlags::from_raw(vk::AccessFlags::TRANSFER_READ.as_raw() | vk::AccessFlags::TRANSFER_WRITE.as_raw()));
            self.wait(cmd, COMPUTE, COPY);
            let layers = vk::ImageSubresourceLayers { aspect_mask: vk::ImageAspectFlags::COLOR, mip_level: 0, base_array_layer: 0, layer_count: 1 };
            let part = vk::ImageCopy { src_subresource: layers, dst_subresource: layers, extent: vk::Extent3D { width: frame.render[0], height: frame.render[1], depth: 1 }, ..Default::default() };
            self.dev.cmd_copy_image(cmd, from.image, general, given.color, general, &[part]);
            let everything = (vk::PipelineStageFlags::ALL_COMMANDS, vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE);
            self.wait(cmd, COPY, everything);
            self.dev.cmd_write_timestamp(cmd, vk::PipelineStageFlags::BOTTOM_OF_PIPE, self.queries, clock + 1);
        }
        Ok(())
    }

    /// The memory a picture takes.
    ///
    /// # Safety
    /// A live picture of this device.
    pub unsafe fn bytes_of(&self, picture: vk::Image) -> u64 {
        // SAFETY: the caller's promise.
        unsafe { self.dev.get_image_memory_requirements(picture) }.size
    }

    /// What the card spent on the smoke of a picture a few back, milliseconds.
    pub fn cost_ms(&self) -> Option<f64> {
        if self.frames < RING as u64 {
            return None;
        }
        let mut times = [0u64; 2];
        // SAFETY: two clocks written some fifteen pictures ago. If the card has not got there, it says so.
        unsafe { self.dev.get_query_pool_results(self.queries, 2 * ((self.ring + 1) % RING) as u32, &mut times, vk::QueryResultFlags::TYPE_64) }.ok()?;
        (times[1] > times[0]).then(|| (times[1] - times[0]) as f64 * f64::from(self.card.ns_per_tick) / 1e6).filter(|ms| *ms > 0.0 && *ms < 1000.0)
    }
}

const COMPUTE: (vk::PipelineStageFlags, vk::AccessFlags) =
    (vk::PipelineStageFlags::COMPUTE_SHADER, vk::AccessFlags::from_raw(vk::AccessFlags::SHADER_READ.as_raw() | vk::AccessFlags::SHADER_WRITE.as_raw()));

/// In the game this only happens when making it failed half way: once it draws, it stays until the game ends.
impl Drop for SmokeVk {
    fn drop(&mut self) {
        // SAFETY: all ours, and nothing recorded still uses it. Null ones are allowed.
        unsafe {
            for t in self.textures.iter().flatten().chain(self.old.iter().map(|o| &o.1)) {
                self.give_back(*t);
            }
            self.views.iter().flatten().for_each(|v| self.dev.destroy_image_view(*v, None));
            self.passes.iter().for_each(|p| self.dev.destroy_pipeline(*p, None));
            self.dev.destroy_query_pool(self.queries, None);
            self.dev.destroy_buffer(self.upload.0, None);
            self.dev.free_memory(self.upload.1, None);
            self.dev.destroy_descriptor_pool(self.pool, None);
            self.dev.destroy_pipeline_layout(self.layout, None);
            self.dev.destroy_descriptor_set_layout(self.set_layout, None);
            self.dev.destroy_sampler(self.sampler, None);
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    //! Runs the smoke on a real Vulkan device (a software one will do), with Vulkan's own checker watching when it is
    //! installed. `cargo test --lib smoke_on_vulkan -- --ignored --nocapture`; with SMOKE_PICTURES set to a folder it
    //! also writes the pictures there.
    use super::*;
    use crate::smoke::{Around, Car, Smoke, View};
    use crate::smoke_scenes::{films, half, scene};
    use std::ffi::{c_void, CStr};
    use std::sync::Mutex;

    static SAID: Mutex<Vec<String>> = Mutex::new(Vec::new());
    unsafe extern "system" fn hear(_: vk::DebugUtilsMessageSeverityFlagsEXT, _: vk::DebugUtilsMessageTypeFlagsEXT, d: *const vk::DebugUtilsMessengerCallbackDataEXT, _: *mut c_void) -> vk::Bool32 {
        let text = unsafe { CStr::from_ptr((*d).p_message) }.to_string_lossy().into_owned();
        SAID.lock().unwrap().push(text);
        vk::FALSE
    }

    pub(crate) struct Rig {
        pub(crate) dev: ash::Device,
        #[cfg_attr(not(windows), allow(dead_code))]
        pub(crate) physical: vk::PhysicalDevice,
        pub(crate) card: Card,
        queue: vk::Queue,
        pub(crate) cmd: vk::CommandBuffer,
        watched: bool,
    }
    /// A picture or a buffer of the test's own; the device ends with the process.
    pub(crate) fn host(rig: &Rig, bytes: u64) -> (vk::Buffer, *mut u8) {
        unsafe {
            let b = rig.dev.create_buffer(&vk::BufferCreateInfo::default().size(bytes).usage(vk::BufferUsageFlags::TRANSFER_SRC | vk::BufferUsageFlags::TRANSFER_DST), None).unwrap();
            let need = rig.dev.get_buffer_memory_requirements(b);
            let m = allocate(rig, need, vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT);
            rig.dev.bind_buffer_memory(b, m, 0).unwrap();
            (b, rig.dev.map_memory(m, 0, vk::WHOLE_SIZE, vk::MemoryMapFlags::empty()).unwrap().cast())
        }
    }
    fn allocate(rig: &Rig, need: vk::MemoryRequirements, wanted: vk::MemoryPropertyFlags) -> vk::DeviceMemory {
        let kind = rig.card.memory.memory_types_as_slice().iter().enumerate().position(|(i, k)| need.memory_type_bits >> i & 1 == 1 && k.property_flags.contains(wanted)).unwrap();
        unsafe { rig.dev.allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(need.size).memory_type_index(kind as u32), None).unwrap() }
    }

    impl Rig {
        pub(crate) fn new() -> Rig {
            unsafe {
                let lib = Box::leak(Box::new(libloading::Library::new(if cfg!(windows) { "vulkan-1.dll" } else { "libvulkan.so.1" }).expect("Vulkan's loader")));
                let get: libloading::Symbol<vk::PFN_vkGetInstanceProcAddr> = lib.get(b"vkGetInstanceProcAddr\0").unwrap();
                let entry = ash::Entry::from_static_fn(ash::StaticFn { get_instance_proc_addr: *get });
                let checker = c"VK_LAYER_KHRONOS_validation";
                let watched = entry.enumerate_instance_layer_properties().unwrap().iter().any(|l| l.layer_name_as_c_str() == Ok(checker));
                let (layers, extensions) = if watched { (vec![checker.as_ptr()], vec![ash::ext::debug_utils::NAME.as_ptr()]) } else { (vec![], vec![]) };
                let sync = [vk::ValidationFeatureEnableEXT::SYNCHRONIZATION_VALIDATION];
                let mut more = vk::ValidationFeaturesEXT::default().enabled_validation_features(&sync);
                let app = vk::ApplicationInfo::default().api_version(vk::API_VERSION_1_3);
                let mut info = vk::InstanceCreateInfo::default().application_info(&app).enabled_layer_names(&layers).enabled_extension_names(&extensions);
                if watched {
                    info = info.push_next(&mut more);
                }
                let instance = entry.create_instance(&info, None).unwrap();
                if watched {
                    let hears = vk::DebugUtilsMessengerCreateInfoEXT::default()
                        .message_severity(vk::DebugUtilsMessageSeverityFlagsEXT::ERROR | vk::DebugUtilsMessageSeverityFlagsEXT::WARNING)
                        .message_type(vk::DebugUtilsMessageTypeFlagsEXT::VALIDATION)
                        .pfn_user_callback(Some(hear));
                    ash::ext::debug_utils::Instance::new(&entry, &instance).create_debug_utils_messenger(&hears, None).unwrap();
                }
                let physical = instance.enumerate_physical_devices().unwrap()[0];
                let about = instance.get_physical_device_properties(physical);
                println!("on {:?}, checked by Vulkan's own checker: {watched}", about.device_name_as_c_str());
                for f in WRITTEN {
                    assert!(instance.get_physical_device_format_properties(physical, f).optimal_tiling_features.contains(vk::FormatFeatureFlags::STORAGE_IMAGE), "{}", f.as_raw());
                }
                let queues = [vk::DeviceQueueCreateInfo::default().queue_priorities(&[1.0])];
                let features = vk::PhysicalDeviceFeatures::default().shader_storage_image_read_without_format(true).shader_storage_image_write_without_format(true);
                let dev = instance.create_device(physical, &vk::DeviceCreateInfo::default().queue_create_infos(&queues).enabled_features(&features), None).unwrap();
                let card = Card { memory: instance.get_physical_device_memory_properties(physical), ns_per_tick: about.limits.timestamp_period };
                let pool = dev.create_command_pool(&vk::CommandPoolCreateInfo::default().flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER), None).unwrap();
                let cmd = dev.allocate_command_buffers(&vk::CommandBufferAllocateInfo::default().command_pool(pool).command_buffer_count(1)).unwrap()[0];
                let queue = dev.get_device_queue(0, 0);
                dev.begin_command_buffer(cmd, &vk::CommandBufferBeginInfo::default()).unwrap();
                Rig { dev, physical, card, queue, cmd, watched }
            }
        }
        pub(crate) fn go(&self) {
            unsafe {
                self.dev.end_command_buffer(self.cmd).unwrap();
                self.dev.queue_submit(self.queue, &[vk::SubmitInfo::default().command_buffers(&[self.cmd])], vk::Fence::null()).unwrap();
                self.dev.queue_wait_idle(self.queue).unwrap();
                self.dev.begin_command_buffer(self.cmd, &vk::CommandBufferBeginInfo::default()).unwrap();
            }
        }
        /// As the game's are made in WingVIn: no writing from a shader for depth, GENERAL throughout.
        pub(crate) fn image(&self, format: vk::Format, size: [u32; 2], depth: bool) -> vk::Image {
            unsafe {
                let usage = vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_SRC | vk::ImageUsageFlags::TRANSFER_DST | if depth { vk::ImageUsageFlags::DEPTH_STENCIL_ATTACHMENT } else { vk::ImageUsageFlags::empty() };
                let info = vk::ImageCreateInfo::default().image_type(vk::ImageType::TYPE_2D).format(format).extent(vk::Extent3D { width: size[0], height: size[1], depth: 1 });
                let image = self.dev.create_image(&info.mip_levels(1).array_layers(1).samples(vk::SampleCountFlags::TYPE_1).usage(usage), None).unwrap();
                let m = allocate(self, self.dev.get_image_memory_requirements(image), vk::MemoryPropertyFlags::DEVICE_LOCAL);
                self.dev.bind_image_memory(image, m, 0).unwrap();
                let aspect_mask = if depth { vk::ImageAspectFlags::DEPTH | vk::ImageAspectFlags::STENCIL } else { vk::ImageAspectFlags::COLOR };
                let first = [vk::ImageMemoryBarrier::default().new_layout(vk::ImageLayout::GENERAL).image(image).dst_access_mask(vk::AccessFlags::MEMORY_WRITE)
                    .subresource_range(vk::ImageSubresourceRange { aspect_mask, ..colour() })];
                self.dev.cmd_pipeline_barrier(self.cmd, vk::PipelineStageFlags::TOP_OF_PIPE, vk::PipelineStageFlags::ALL_COMMANDS, vk::DependencyFlags::empty(), &[], &[], &first);
                image
            }
        }
        pub(crate) fn whole(&self) {
            let all = [vk::MemoryBarrier::default().src_access_mask(vk::AccessFlags::MEMORY_WRITE).dst_access_mask(vk::AccessFlags::MEMORY_READ | vk::AccessFlags::MEMORY_WRITE)];
            unsafe { self.dev.cmd_pipeline_barrier(self.cmd, vk::PipelineStageFlags::ALL_COMMANDS, vk::PipelineStageFlags::ALL_COMMANDS, vk::DependencyFlags::empty(), &all, &[], &[]) };
        }
    }
    pub(crate) fn part(size: [u32; 2], aspect_mask: vk::ImageAspectFlags) -> [vk::BufferImageCopy; 1] {
        [vk::BufferImageCopy { image_subresource: vk::ImageSubresourceLayers { aspect_mask, mip_level: 0, base_array_layer: 0, layer_count: 1 }, image_extent: vk::Extent3D { width: size[0], height: size[1], depth: 1 }, ..Default::default() }]
    }

    fn to_half(v: f32) -> u16 {
        let b = v.to_bits();
        let e = (b >> 23 & 255) as i32 - 112;
        if e <= 0 { 0 } else { (e as u16) << 10 | (b >> 13 & 1023) as u16 }
    }
    pub(crate) fn halves(raw: &[u8]) -> Vec<f32> {
        raw.chunks_exact(2).map(|b| half(u16::from_le_bytes([b[0], b[1]]))).collect()
    }
    pub(crate) fn packed(sky: &[f32], format: vk::Format) -> Vec<u8> {
        if format == FOUR {
            return sky.iter().flat_map(|v| to_half(*v).to_le_bytes()).collect();
        }
        let one = |c: &[f32]| {
            if format == vk::Format::E5B9G9R9_UFLOAT_PACK32 {
                let e = (c[0].max(c[1]).max(c[2]).log2().floor() as i32 + 16).max(0);
                let part = |v: f32| (v / 2f32.powi(e - 24)) as u32;
                part(c[0]) | part(c[1]) << 9 | part(c[2]) << 18 | (e as u32) << 27
            } else {
                u32::from(to_half(c[0]) >> 4) | u32::from(to_half(c[1]) >> 4) << 11 | u32::from(to_half(c[2]) >> 5) << 22
            }
        };
        sky.chunks(4).flat_map(|c| one(c).to_le_bytes()).collect()
    }
    fn unpacked(raw: &[u8], format: vk::Format) -> Vec<f32> {
        let words = raw.chunks_exact(4).map(|b| u32::from_le_bytes(b.try_into().unwrap()));
        words
            .flat_map(|w| {
                if format == vk::Format::E5B9G9R9_UFLOAT_PACK32 {
                    let scale = 2f32.powi((w >> 27) as i32 - 24);
                    [(w & 511) as f32 * scale, (w >> 9 & 511) as f32 * scale, (w >> 18 & 511) as f32 * scale, 1.0]
                } else {
                    [half(((w & 0x7FF) << 4) as u16), half(((w >> 11 & 0x7FF) << 4) as u16), half(((w >> 22) << 5) as u16), 1.0]
                }
            })
            .collect()
    }

    /// Runs `seconds` of a drive over a picture that is as the game would have drawn it anew each time.
    fn film(rig: &Rig, name: &str, format: vk::Format, drawn: [u32; 2], seconds: f32, size: [u32; 2], around: &Around, drive: &dyn Fn(f32) -> Car, camera: &dyn Fn(&Car) -> View) -> (Vec<f32>, Vec<f32>) {
        let mut gpu = unsafe { SmokeVk::new(rig.dev.clone(), rig.card) }.expect("the smoke's shaders and textures");
        let mut state = Smoke::default();
        let dt = 1.0 / 25.0;
        let steps = (seconds / dt) as usize;
        let last = drive(steps as f32 * dt);
        let (sky, ground) = scene(&camera(&last), &last, size);
        let given = Given {
            color: rig.image(format, drawn, false),
            color_format: format,
            size: drawn,
            depth: rig.image(vk::Format::D32_SFLOAT_S8_UINT, drawn, true),
            depth_format: vk::Format::D32_SFLOAT_S8_UINT,
        };
        let texels = u64::from(size[0] * size[1]);
        let (pixels, depths, back) = (host(rig, texels * 8), host(rig, texels * 4), host(rig, texels * 8));
        unsafe {
            let raw = packed(&sky, format);
            std::ptr::copy_nonoverlapping(raw.as_ptr(), pixels.1, raw.len());
            std::ptr::copy_nonoverlapping(ground.as_ptr().cast::<u8>(), depths.1, ground.len() * 4);
            let general = vk::ImageLayout::GENERAL;
            rig.dev.cmd_copy_buffer_to_image(rig.cmd, depths.0, given.depth, general, &part(size, vk::ImageAspectFlags::DEPTH));
            for i in 0..=steps {
                let c = drive(i as f32 * dt);
                rig.whole();
                rig.dev.cmd_copy_buffer_to_image(rig.cmd, pixels.0, given.color, general, &part(size, vk::ImageAspectFlags::COLOR));
                rig.whole();
                if let Some(f) = state.frame(Some(c), &camera(&c), dt, 2, 1.0, size, around) {
                    gpu.record(rig.cmd, &given, &f).unwrap();
                }
                rig.go();
            }
            rig.dev.cmd_copy_image_to_buffer(rig.cmd, given.color, general, back.0, &part(size, vk::ImageAspectFlags::COLOR));
            rig.whole();
            rig.go();
        }
        println!("{name}: {steps} steps, one of the last cost {:?} ms on this device", gpu.cost_ms());
        let raw = |n: u64| unsafe { std::slice::from_raw_parts(back.1, (texels * n) as usize) };
        let with = if format == FOUR { halves(raw(8)) } else { unpacked(raw(4), format) };
        if let Some(dir) = std::env::var_os("SMOKE_PICTURES") {
            let mut ppm = format!("P6 {} {} 255\n", size[0], size[1]).into_bytes();
            ppm.extend(with.chunks(4).flat_map(|c| [c[0], c[1], c[2]]).map(|v| ((v / (1.0 + v * 0.35)).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8));
            std::fs::write(std::path::Path::new(&dir).join(format!("{name}.ppm")), ppm).unwrap();
        }
        let wrong = SAID.lock().unwrap().clone();
        assert!(wrong.is_empty(), "Vulkan's checker, {} times: {:#?}", wrong.len(), &wrong[..wrong.len().min(3)]);
        (with, sky)
    }

    #[test]
    #[ignore = "needs a graphics card (or a software one)"]
    fn smoke_on_vulkan() {
        let rig = Rig::new();
        assert!(rig.watched || std::env::var_os("SMOKE_UNCHECKED").is_some(), "Vulkan's checker is not installed; SMOKE_UNCHECKED=1 goes on without it");
        films(&mut |name, seconds, size, around, drive, camera| film(&rig, name, FOUR, size, seconds, size, around, drive, camera));
    }

    /// How much of the smoke is seen, four times a second, after a burnout ends. SMOKE_LEVEL: 1 light, 2 normal, 3 thick.
    #[test]
    #[ignore = "needs a graphics card (or a software one)"]
    fn the_smoke_of_a_burnout_thins_out_until_nothing_is_left() {
        let level: u32 = std::env::var("SMOKE_LEVEL").map_or(2, |v| v.parse().unwrap());
        let rig = Rig::new();
        let (size, dt, stop) = ([320, 180], 1.0 / 16.0, 2.5);
        let at = [3000.0, -1200.0, 30.6];
        let drive = |t: f32| crate::smoke_scenes::car(at, 0.0, [0.0; 3], 0.0, if t < stop { 14.0 } else { 0.0 });
        let view = crate::smoke_scenes::look([3005.0, -1208.0, 33.0], [3000.0, -1200.5, 30.9]);
        let mut gpu = unsafe { SmokeVk::new(rig.dev.clone(), rig.card) }.expect("the smoke's shaders and textures");
        let (sky, ground) = scene(&view, &drive(0.0), size);
        let depth_format = vk::Format::D32_SFLOAT_S8_UINT;
        let given = Given { color: rig.image(FOUR, size, false), color_format: FOUR, size, depth: rig.image(depth_format, size, true), depth_format };
        let texels = u64::from(size[0] * size[1]);
        let (pixels, depths, back) = (host(&rig, texels * 8), host(&rig, texels * 4), host(&rig, texels * 8));
        let general = vk::ImageLayout::GENERAL;
        let mut state = Smoke::default();
        let mut seen: Vec<(f32, f32)> = Vec::new();
        unsafe {
            let raw = packed(&sky, FOUR);
            std::ptr::copy_nonoverlapping(raw.as_ptr(), pixels.1, raw.len());
            std::ptr::copy_nonoverlapping(ground.as_ptr().cast::<u8>(), depths.1, ground.len() * 4);
            rig.dev.cmd_copy_buffer_to_image(rig.cmd, depths.0, given.depth, general, &part(size, vk::ImageAspectFlags::DEPTH));
            for i in 0.. {
                let t = i as f32 * dt;
                rig.whole();
                rig.dev.cmd_copy_buffer_to_image(rig.cmd, pixels.0, given.color, general, &part(size, vk::ImageAspectFlags::COLOR));
                rig.whole();
                let frame = state.frame(Some(drive(t)), &view, dt, level, 1.0, size, &Around::default());
                if let Some(f) = &frame {
                    gpu.record(rig.cmd, &given, f).unwrap();
                }
                rig.dev.cmd_copy_image_to_buffer(rig.cmd, given.color, general, back.0, &part(size, vk::ImageAspectFlags::COLOR));
                rig.whole();
                rig.go();
                if t >= stop && i % 4 == 0 {
                    let with = halves(std::slice::from_raw_parts(back.1, texels as usize * 8));
                    seen.push((t - stop, with.iter().zip(&sky).map(|(a, b)| (a - b).abs()).sum::<f32>() / sky.len() as f32));
                    if let Some(dir) = std::env::var_os("SMOKE_PICTURES") {
                        let mut ppm = format!("P6 {} {} 255\n", size[0], size[1]).into_bytes();
                        ppm.extend(with.chunks(4).flat_map(|c| [c[0], c[1], c[2]]).map(|v| ((v / (1.0 + v * 0.35)).clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0) as u8));
                        std::fs::write(std::path::Path::new(&dir).join(format!("fade-{level}-{:05.2}.ppm", t - stop)), ppm).unwrap();
                    }
                }
                if t > stop && frame.is_none() || t > stop + 20.0 {
                    break;
                }
            }
        }
        let full = seen[0].1;
        let share: Vec<(f32, f32)> = seen.iter().map(|s| (s.0, s.1 / full)).collect();
        println!("level {level}, seconds after the burnout and share still seen: {}", share.iter().map(|s| format!("{:.2}:{:.3}", s.0, s.1)).collect::<Vec<_>>().join(" "));
        let wrong = SAID.lock().unwrap().clone();
        assert!(wrong.is_empty(), "Vulkan's checker: {:#?}", wrong.first());
        let first = |below: f32| share.iter().find(|s| s.1 < below).map_or(99.0, |s| s.0);
        let gone = crate::smoke::gone_after(level);
        assert!((0.6 * gone..1.5 * gone + 0.5).contains(&first(0.05)), "nearly gone after {} s, wanted about {gone}", first(0.05));
        assert!(share.windows(2).all(|w| w[0].1 - w[1].1 < 0.45), "it goes bit by bit");
    }

    /// WingVIn may keep the picture in 32 bits a pixel, and draw only a part of it: the smoke has to look the same.
    #[test]
    #[ignore = "needs a graphics card (or a software one)"]
    fn a_picture_of_another_kind_gets_the_same_smoke() {
        let rig = Rig::new();
        let size = [480, 270];
        let around = Around::default();
        let at = [3000.0, -1200.0, 30.6];
        let burn = |t: f32| crate::smoke_scenes::car(at, 0.0, [0.0; 3], 0.0, if t > 0.1 { 14.0 } else { 0.0 });
        let behind = |_: &Car| crate::smoke_scenes::look([3005.0, -1208.0, 33.0], [3000.0, -1200.5, 30.9]);
        let one = |name: &str, format, drawn| film(&rig, name, format, drawn, 1.6, size, &around, &burn, &behind);
        let (best, sky) = one("burnout-16-bit", FOUR, size);
        assert!(best.iter().zip(&sky).filter(|(a, b)| (**a - **b).abs() > 0.05).count() > 2000, "there is smoke in it");
        for (name, format, drawn) in [
            ("burnout-larger-picture", FOUR, [640, 400]),
            ("burnout-11-bit", vk::Format::B10G11R11_UFLOAT_PACK32, size),
            ("burnout-shared-exponent", vk::Format::E5B9G9R9_UFLOAT_PACK32, size),
        ] {
            let (with, _) = one(name, format, drawn);
            let off = with.chunks(4).zip(best.chunks(4)).flat_map(|(a, b)| (0..3).map(|k| (a[k] - b[k]).abs() / (b[k] + 0.05))).fold(0.0, f32::max);
            assert!(off < 0.05, "{name}: off by {off}");
        }
    }

    #[test]
    fn only_pictures_whose_kind_is_known_are_written() {
        assert_eq!(packing(FOUR), Some(0.0));
        assert_eq!(packing(vk::Format::B10G11R11_UFLOAT_PACK32), Some(1.0));
        assert_eq!(packing(vk::Format::E5B9G9R9_UFLOAT_PACK32), Some(2.0));
        assert_eq!(packing(vk::Format::R8G8B8A8_UNORM), None);
    }

    #[test]
    fn every_shader_is_there_whole() {
        for (name, code) in SHADERS {
            assert_eq!(code[..4], 0x0723_0203u32.to_le_bytes(), "{name}");
            assert!(code.len() % 4 == 0 && code.as_ptr() as usize % 4 == 0 && name.ends_with('\0'), "{name}");
        }
        assert_eq!(Pass::Pack as usize + 1, SHADERS.len());
    }
}
