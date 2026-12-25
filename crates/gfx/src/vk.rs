// SPDX-License-Identifier: AGPL-3.0-or-later
//! Vulkan 1.0 backend (the primary renderer).
//!
//! One pipeline draws every instanced quad. The atlas lives in a
//! device-local image updated from per-frame staging buffers. Every Vulkan
//! object is destroyed in `Drop` after `device_wait_idle`, so nothing leaks,
//! even across swapchain recreation (which also happens on Android resume).

use std::ffi::{c_char, CStr};

use ash::{khr, vk};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle};

use crate::{Atlas, Frame, Instance, Renderer};

const FRAMES_IN_FLIGHT: usize = 2;
/// The atlas, and videos and canvases: shown, or no longer but still in use
/// by a frame under way.
const MAX_SETS: u32 = (1 + crate::MAX_MEDIA * (FRAMES_IN_FLIGHT + 1)) as u32;
const VERT_SPV: &[u8] = include_bytes!("../shaders/vk.vert.spv");
const FRAG_SPV: &[u8] = include_bytes!("../shaders/vk.frag.spv");

struct Buffer {
    buffer: vk::Buffer,
    memory: vk::DeviceMemory,
    size: u64,
    ptr: *mut u8,
}

struct FrameRes {
    cmd: vk::CommandBuffer,
    image_available: vk::Semaphore,
    fence: vk::Fence,
    instances: Option<Buffer>,
    staging: Option<Buffer>,
    media_staging: Option<Buffer>,
    /// Textures to destroy once this frame is waited for again.
    retired: Vec<MediaTex>,
}

/// The texture of a video or canvas.
struct MediaTex {
    image: vk::Image,
    memory: vk::DeviceMemory,
    view: vk::ImageView,
    set: vk::DescriptorSet,
    size: (u32, u32),
    version: u64,
}

struct Swapchain {
    swapchain: vk::SwapchainKHR,
    views: Vec<vk::ImageView>,
    framebuffers: Vec<vk::Framebuffer>,
    render_finished: Vec<vk::Semaphore>,
    extent: vk::Extent2D,
}

pub struct VkRenderer {
    media: std::collections::HashMap<u64, MediaTex>,
    _entry: ash::Entry,
    instance: ash::Instance,
    surface_fn: khr::surface::Instance,
    surface: vk::SurfaceKHR,
    physical: vk::PhysicalDevice,
    device: ash::Device,
    swapchain_fn: khr::swapchain::Device,
    queue: vk::Queue,
    queue_family: u32,
    mem_props: vk::PhysicalDeviceMemoryProperties,
    format: vk::SurfaceFormatKHR,
    render_pass: vk::RenderPass,
    set_layout: vk::DescriptorSetLayout,
    pipeline_layout: vk::PipelineLayout,
    pipeline: vk::Pipeline,
    pool: vk::CommandPool,
    desc_pool: vk::DescriptorPool,
    desc_set: vk::DescriptorSet,
    sampler: vk::Sampler,
    atlas_image: vk::Image,
    atlas_memory: vk::DeviceMemory,
    atlas_view: vk::ImageView,
    atlas_size: u32,
    atlas_generation: u64,
    atlas_initialized: bool,
    frames: Vec<FrameRes>,
    frame_index: usize,
    swapchain: Option<Swapchain>,
    width: u32,
    height: u32,
    needs_recreate: bool,
    device_name: String,
    /// False while initialising: on failure the caller destroys the instance.
    owns_instance: bool,
}

fn vk_err(what: &str) -> impl Fn(vk::Result) -> String + '_ {
    move |e| format!("{what}: {e:?}")
}

impl VkRenderer {
    /// Create a Vulkan renderer for `window`.
    ///
    /// # Safety
    /// `window` must outlive the renderer.
    pub unsafe fn new<W: HasWindowHandle + HasDisplayHandle>(window: &W, width: u32, height: u32) -> Result<VkRenderer, String> {
        let entry = ash::Entry::load().map_err(|e| format!("Vulkan loader not found: {e}"))?;
        let raw_display = window.display_handle().map_err(|e| e.to_string())?.as_raw();
        let raw_window = window.window_handle().map_err(|e| e.to_string())?.as_raw();

        let mut exts: Vec<*const c_char> = ash_window::enumerate_required_extensions(raw_display)
            .map_err(vk_err("surface extensions"))?
            .to_vec();
        let app_name = c"Raccoon";
        let app_info = vk::ApplicationInfo::default()
            .application_name(app_name)
            .application_version(vk::make_api_version(0, 0, 1, 0))
            .engine_name(app_name)
            .engine_version(vk::make_api_version(0, 0, 1, 0))
            .api_version(vk::API_VERSION_1_0);

        let mut layers: Vec<*const c_char> = Vec::new();
        let validation = c"VK_LAYER_KHRONOS_validation";
        if std::env::var_os("RACCOON_VK_VALIDATION").is_some() {
            let available = entry.enumerate_instance_layer_properties().unwrap_or_default();
            if available.iter().any(|l| CStr::from_ptr(l.layer_name.as_ptr()) == validation) {
                layers.push(validation.as_ptr());
                exts.push(ash::ext::debug_utils::NAME.as_ptr());
            } else {
                eprintln!("raccoon: Vulkan validation layer requested but not installed");
            }
        }
        let instance_info = vk::InstanceCreateInfo::default()
            .application_info(&app_info)
            .enabled_extension_names(&exts)
            .enabled_layer_names(&layers);
        let instance = entry.create_instance(&instance_info, None).map_err(vk_err("create instance"))?;

        // From here on, clean up the instance if anything fails.
        let result = Self::init_device(entry.clone(), instance.clone(), raw_display, raw_window, width, height);
        match result {
            Ok(r) => Ok(r),
            Err(e) => {
                instance.destroy_instance(None);
                Err(e)
            }
        }
    }

    unsafe fn init_device(
        entry: ash::Entry,
        instance: ash::Instance,
        raw_display: raw_window_handle::RawDisplayHandle,
        raw_window: raw_window_handle::RawWindowHandle,
        width: u32,
        height: u32,
    ) -> Result<VkRenderer, String> {
        let surface_fn = khr::surface::Instance::new(&entry, &instance);
        let surface = ash_window::create_surface(&entry, &instance, raw_display, raw_window, None).map_err(vk_err("create surface"))?;

        let pick = || -> Result<(vk::PhysicalDevice, u32, String), String> {
            let devices = instance.enumerate_physical_devices().map_err(vk_err("enumerate devices"))?;
            let mut best: Option<(i32, vk::PhysicalDevice, u32, String)> = None;
            let prefer = std::env::var("RACCOON_VK_DEVICE").ok().map(|s| s.to_lowercase());
            for pd in devices {
                let props = instance.get_physical_device_properties(pd);
                let name = CStr::from_ptr(props.device_name.as_ptr()).to_string_lossy().into_owned();
                let has_swapchain = instance
                    .enumerate_device_extension_properties(pd)
                    .unwrap_or_default()
                    .iter()
                    .any(|e| CStr::from_ptr(e.extension_name.as_ptr()) == khr::swapchain::NAME);
                if !has_swapchain {
                    continue;
                }
                let families = instance.get_physical_device_queue_family_properties(pd);
                for (i, f) in families.iter().enumerate() {
                    let present = surface_fn.get_physical_device_surface_support(pd, i as u32, surface).unwrap_or(false);
                    if f.queue_flags.contains(vk::QueueFlags::GRAPHICS) && present {
                        let mut score = match props.device_type {
                            vk::PhysicalDeviceType::DISCRETE_GPU => 30,
                            vk::PhysicalDeviceType::INTEGRATED_GPU => 20,
                            vk::PhysicalDeviceType::VIRTUAL_GPU => 10,
                            vk::PhysicalDeviceType::CPU => 1,
                            _ => 5,
                        };
                        if prefer.as_ref().map_or(false, |p| name.to_lowercase().contains(p)) {
                            score += 100;
                        }
                        if best.as_ref().map_or(true, |b| score > b.0) {
                            best = Some((score, pd, i as u32, name.clone()));
                        }
                        break;
                    }
                }
            }
            best.map(|b| (b.1, b.2, b.3)).ok_or_else(|| "no Vulkan device can present to this window".into())
        };
        let (physical, queue_family, device_name) = match pick() {
            Ok(x) => x,
            Err(e) => {
                surface_fn.destroy_surface(surface, None);
                return Err(e);
            }
        };

        let priorities = [1.0f32];
        let queue_info = [vk::DeviceQueueCreateInfo::default().queue_family_index(queue_family).queue_priorities(&priorities)];
        let dev_exts = [khr::swapchain::NAME.as_ptr()];
        let device_info = vk::DeviceCreateInfo::default().queue_create_infos(&queue_info).enabled_extension_names(&dev_exts);
        let device = match instance.create_device(physical, &device_info, None) {
            Ok(d) => d,
            Err(e) => {
                surface_fn.destroy_surface(surface, None);
                return Err(format!("create device: {e:?}"));
            }
        };
        let queue = device.get_device_queue(queue_family, 0);
        let swapchain_fn = khr::swapchain::Device::new(&instance, &device);
        let mem_props = instance.get_physical_device_memory_properties(physical);

        let formats = surface_fn.get_physical_device_surface_formats(physical, surface).unwrap_or_default();
        let format = formats
            .iter()
            .copied()
            .find(|f| matches!(f.format, vk::Format::B8G8R8A8_UNORM | vk::Format::R8G8B8A8_UNORM))
            .or(formats.first().copied())
            .unwrap_or(vk::SurfaceFormatKHR { format: vk::Format::B8G8R8A8_UNORM, color_space: vk::ColorSpaceKHR::SRGB_NONLINEAR });

        // The renderer is assembled incrementally; Drop handles partial state
        // via null handles (destroying VK_NULL_HANDLE is a no-op).
        let mut r = VkRenderer {
            _entry: entry,
            instance,
            surface_fn,
            surface,
            physical,
            device,
            swapchain_fn,
            queue,
            queue_family,
            mem_props,
            format,
            render_pass: vk::RenderPass::null(),
            set_layout: vk::DescriptorSetLayout::null(),
            pipeline_layout: vk::PipelineLayout::null(),
            pipeline: vk::Pipeline::null(),
            pool: vk::CommandPool::null(),
            desc_pool: vk::DescriptorPool::null(),
            desc_set: vk::DescriptorSet::null(),
            sampler: vk::Sampler::null(),
            media: Default::default(),
            atlas_image: vk::Image::null(),
            atlas_memory: vk::DeviceMemory::null(),
            atlas_view: vk::ImageView::null(),
            atlas_size: 0,
            atlas_generation: 0,
            atlas_initialized: false,
            frames: Vec::new(),
            frame_index: 0,
            swapchain: None,
            width,
            height,
            needs_recreate: false,
            device_name,
            owns_instance: false,
        };
        r.create_static()?;
        r.create_swapchain()?;
        r.owns_instance = true;
        Ok(r)
    }

    pub fn device_name(&self) -> &str {
        &self.device_name
    }

    fn find_memory(&self, bits: u32, flags: vk::MemoryPropertyFlags) -> Option<u32> {
        (0..self.mem_props.memory_type_count).find(|&i| {
            bits & (1 << i) != 0 && self.mem_props.memory_types[i as usize].property_flags.contains(flags)
        })
    }

    unsafe fn create_buffer(&self, size: u64, usage: vk::BufferUsageFlags) -> Result<Buffer, String> {
        let info = vk::BufferCreateInfo::default().size(size).usage(usage).sharing_mode(vk::SharingMode::EXCLUSIVE);
        let buffer = self.device.create_buffer(&info, None).map_err(vk_err("create buffer"))?;
        let req = self.device.get_buffer_memory_requirements(buffer);
        let Some(mt) = self.find_memory(req.memory_type_bits, vk::MemoryPropertyFlags::HOST_VISIBLE | vk::MemoryPropertyFlags::HOST_COHERENT) else {
            self.device.destroy_buffer(buffer, None);
            return Err("no host-visible memory".into());
        };
        let alloc = vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(mt);
        let memory = match self.device.allocate_memory(&alloc, None) {
            Ok(m) => m,
            Err(e) => {
                self.device.destroy_buffer(buffer, None);
                return Err(format!("allocate buffer memory: {e:?}"));
            }
        };
        self.device.bind_buffer_memory(buffer, memory, 0).map_err(vk_err("bind buffer"))?;
        let ptr = self.device.map_memory(memory, 0, size, vk::MemoryMapFlags::empty()).map_err(vk_err("map"))? as *mut u8;
        Ok(Buffer { buffer, memory, size, ptr })
    }

    unsafe fn destroy_buffer(&self, b: Buffer) {
        self.device.unmap_memory(b.memory);
        self.device.destroy_buffer(b.buffer, None);
        self.device.free_memory(b.memory, None);
    }

    unsafe fn shader(&self, spv: &[u8]) -> Result<vk::ShaderModule, String> {
        let words: Vec<u32> = spv.chunks_exact(4).map(|c| u32::from_le_bytes([c[0], c[1], c[2], c[3]])).collect();
        let info = vk::ShaderModuleCreateInfo::default().code(&words);
        self.device.create_shader_module(&info, None).map_err(vk_err("shader module"))
    }

    unsafe fn create_static(&mut self) -> Result<(), String> {
        let d = &self.device;
        // Render pass.
        let attachment = [vk::AttachmentDescription::default()
            .format(self.format.format)
            .samples(vk::SampleCountFlags::TYPE_1)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::STORE)
            .stencil_load_op(vk::AttachmentLoadOp::DONT_CARE)
            .stencil_store_op(vk::AttachmentStoreOp::DONT_CARE)
            .initial_layout(vk::ImageLayout::UNDEFINED)
            .final_layout(vk::ImageLayout::PRESENT_SRC_KHR)];
        let color_ref = [vk::AttachmentReference::default().attachment(0).layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)];
        let subpass = [vk::SubpassDescription::default().pipeline_bind_point(vk::PipelineBindPoint::GRAPHICS).color_attachments(&color_ref)];
        let dep = [vk::SubpassDependency::default()
            .src_subpass(vk::SUBPASS_EXTERNAL)
            .dst_subpass(0)
            .src_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .dst_stage_mask(vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT)
            .dst_access_mask(vk::AccessFlags::COLOR_ATTACHMENT_WRITE)];
        let rp_info = vk::RenderPassCreateInfo::default().attachments(&attachment).subpasses(&subpass).dependencies(&dep);
        self.render_pass = d.create_render_pass(&rp_info, None).map_err(vk_err("render pass"))?;

        // Descriptor set layout / pipeline layout.
        let binding = [vk::DescriptorSetLayoutBinding::default()
            .binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(1)
            .stage_flags(vk::ShaderStageFlags::FRAGMENT)];
        self.set_layout = d
            .create_descriptor_set_layout(&vk::DescriptorSetLayoutCreateInfo::default().bindings(&binding), None)
            .map_err(vk_err("set layout"))?;
        let push = [vk::PushConstantRange::default().stage_flags(vk::ShaderStageFlags::VERTEX).offset(0).size(8)];
        let set_layouts = [self.set_layout; 2];
        self.pipeline_layout = d
            .create_pipeline_layout(&vk::PipelineLayoutCreateInfo::default().set_layouts(&set_layouts).push_constant_ranges(&push), None)
            .map_err(vk_err("pipeline layout"))?;

        // Pipeline.
        let vs = self.shader(VERT_SPV)?;
        let fs = match self.shader(FRAG_SPV) {
            Ok(f) => f,
            Err(e) => {
                self.device.destroy_shader_module(vs, None);
                return Err(e);
            }
        };
        let entry = c"main";
        let stages = [
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::VERTEX).module(vs).name(entry),
            vk::PipelineShaderStageCreateInfo::default().stage(vk::ShaderStageFlags::FRAGMENT).module(fs).name(entry),
        ];
        let bindings = [vk::VertexInputBindingDescription::default()
            .binding(0)
            .stride(std::mem::size_of::<Instance>() as u32)
            .input_rate(vk::VertexInputRate::INSTANCE)];
        let attrs: Vec<vk::VertexInputAttributeDescription> = (0..crate::ATTRS)
            .map(|i| vk::VertexInputAttributeDescription::default().location(i).binding(0).format(vk::Format::R32G32B32A32_SFLOAT).offset(i * 16))
            .collect();
        let vertex_input = vk::PipelineVertexInputStateCreateInfo::default()
            .vertex_binding_descriptions(&bindings)
            .vertex_attribute_descriptions(&attrs);
        let ia = vk::PipelineInputAssemblyStateCreateInfo::default().topology(vk::PrimitiveTopology::TRIANGLE_STRIP);
        let vp = vk::PipelineViewportStateCreateInfo::default().viewport_count(1).scissor_count(1);
        let rs = vk::PipelineRasterizationStateCreateInfo::default()
            .polygon_mode(vk::PolygonMode::FILL)
            .cull_mode(vk::CullModeFlags::NONE)
            .front_face(vk::FrontFace::COUNTER_CLOCKWISE)
            .line_width(1.0);
        let ms = vk::PipelineMultisampleStateCreateInfo::default().rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let blend = [vk::PipelineColorBlendAttachmentState::default()
            .blend_enable(true)
            .src_color_blend_factor(vk::BlendFactor::SRC_ALPHA)
            .dst_color_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .color_blend_op(vk::BlendOp::ADD)
            .src_alpha_blend_factor(vk::BlendFactor::ONE)
            .dst_alpha_blend_factor(vk::BlendFactor::ONE_MINUS_SRC_ALPHA)
            .alpha_blend_op(vk::BlendOp::ADD)
            .color_write_mask(vk::ColorComponentFlags::RGBA)];
        let cb = vk::PipelineColorBlendStateCreateInfo::default().attachments(&blend);
        let dyn_states = [vk::DynamicState::VIEWPORT, vk::DynamicState::SCISSOR];
        let dynamic = vk::PipelineDynamicStateCreateInfo::default().dynamic_states(&dyn_states);
        let info = [vk::GraphicsPipelineCreateInfo::default()
            .stages(&stages)
            .vertex_input_state(&vertex_input)
            .input_assembly_state(&ia)
            .viewport_state(&vp)
            .rasterization_state(&rs)
            .multisample_state(&ms)
            .color_blend_state(&cb)
            .dynamic_state(&dynamic)
            .layout(self.pipeline_layout)
            .render_pass(self.render_pass)
            .subpass(0)];
        let pipeline = self.device.create_graphics_pipelines(vk::PipelineCache::null(), &info, None);
        self.device.destroy_shader_module(vs, None);
        self.device.destroy_shader_module(fs, None);
        self.pipeline = pipeline.map_err(|(_, e)| format!("pipeline: {e:?}"))?[0];

        // Command pool and per-frame resources.
        let d = &self.device;
        self.pool = d
            .create_command_pool(
                &vk::CommandPoolCreateInfo::default()
                    .queue_family_index(self.queue_family)
                    .flags(vk::CommandPoolCreateFlags::RESET_COMMAND_BUFFER),
                None,
            )
            .map_err(vk_err("command pool"))?;
        let cmds = d
            .allocate_command_buffers(
                &vk::CommandBufferAllocateInfo::default()
                    .command_pool(self.pool)
                    .level(vk::CommandBufferLevel::PRIMARY)
                    .command_buffer_count(FRAMES_IN_FLIGHT as u32),
            )
            .map_err(vk_err("command buffers"))?;
        for cmd in cmds {
            let image_available = d.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).map_err(vk_err("semaphore"))?;
            let fence = d
                .create_fence(&vk::FenceCreateInfo::default().flags(vk::FenceCreateFlags::SIGNALED), None)
                .map_err(vk_err("fence"))?;
            self.frames.push(FrameRes { cmd, image_available, fence, instances: None, staging: None, media_staging: None, retired: Vec::new() });
        }

        // Sampler, descriptors.
        self.sampler = d
            .create_sampler(
                &vk::SamplerCreateInfo::default()
                    .mag_filter(vk::Filter::LINEAR)
                    .min_filter(vk::Filter::LINEAR)
                    .address_mode_u(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_v(vk::SamplerAddressMode::CLAMP_TO_EDGE)
                    .address_mode_w(vk::SamplerAddressMode::CLAMP_TO_EDGE),
                None,
            )
            .map_err(vk_err("sampler"))?;
        let sizes = [vk::DescriptorPoolSize::default().ty(vk::DescriptorType::COMBINED_IMAGE_SAMPLER).descriptor_count(MAX_SETS)];
        self.desc_pool = d
            .create_descriptor_pool(&vk::DescriptorPoolCreateInfo::default().flags(vk::DescriptorPoolCreateFlags::FREE_DESCRIPTOR_SET).max_sets(MAX_SETS).pool_sizes(&sizes), None)
            .map_err(vk_err("descriptor pool"))?;
        self.desc_set = d
            .allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.desc_pool).set_layouts(&set_layouts))
            .map_err(vk_err("descriptor set"))?[0];
        Ok(())
    }

    unsafe fn create_atlas(&mut self, size: u32) -> Result<(), String> {
        self.destroy_atlas();
        (self.atlas_image, self.atlas_memory, self.atlas_view) = self.create_texture(size, size)?;
        self.point(self.desc_set, self.atlas_view);
        self.atlas_size = size;
        self.atlas_initialized = false;
        Ok(())
    }

    unsafe fn create_texture(&self, w: u32, h: u32) -> Result<(vk::Image, vk::DeviceMemory, vk::ImageView), String> {
        let d = &self.device;
        let info = vk::ImageCreateInfo::default()
            .image_type(vk::ImageType::TYPE_2D)
            .format(vk::Format::R8G8B8A8_UNORM)
            .extent(vk::Extent3D { width: w, height: h, depth: 1 })
            .mip_levels(1)
            .array_layers(1)
            .samples(vk::SampleCountFlags::TYPE_1)
            .tiling(vk::ImageTiling::OPTIMAL)
            .usage(vk::ImageUsageFlags::SAMPLED | vk::ImageUsageFlags::TRANSFER_DST)
            .initial_layout(vk::ImageLayout::UNDEFINED);
        let image = d.create_image(&info, None).map_err(vk_err("texture"))?;
        let req = d.get_image_memory_requirements(image);
        let mt = self.find_memory(req.memory_type_bits, vk::MemoryPropertyFlags::DEVICE_LOCAL).ok_or("no device memory")?;
        let memory = d
            .allocate_memory(&vk::MemoryAllocateInfo::default().allocation_size(req.size).memory_type_index(mt), None)
            .map_err(vk_err("texture memory"))?;
        d.bind_image_memory(image, memory, 0).map_err(vk_err("bind texture"))?;
        let view = d
            .create_image_view(
                &vk::ImageViewCreateInfo::default()
                    .image(image)
                    .view_type(vk::ImageViewType::TYPE_2D)
                    .format(vk::Format::R8G8B8A8_UNORM)
                    .subresource_range(color_range()),
                None,
            )
            .map_err(vk_err("texture view"))?;
        Ok((image, memory, view))
    }

    /// Have a descriptor set show a texture.
    unsafe fn point(&self, set: vk::DescriptorSet, view: vk::ImageView) {
        let d = &self.device;
        let image_info = [vk::DescriptorImageInfo::default()
            .sampler(self.sampler)
            .image_view(view)
            .image_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)];
        let write = [vk::WriteDescriptorSet::default()
            .dst_set(set)
            .dst_binding(0)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .image_info(&image_info)];
        d.update_descriptor_sets(&write, &[]);
    }

    unsafe fn destroy_media(&self, m: MediaTex) {
        self.device.destroy_image_view(m.view, None);
        self.device.destroy_image(m.image, None);
        self.device.free_memory(m.memory, None);
        let _ = self.device.free_descriptor_sets(self.desc_pool, &[m.set]);
    }

    /// Bring the textures of videos and canvases up to date.
    unsafe fn record_media(&mut self, cmd: vk::CommandBuffer, fi: usize, atlas: &Atlas) -> Result<(), String> {
        // Waited for: nothing uses what was put aside last time.
        for m in std::mem::take(&mut self.frames[fi].retired) {
            self.destroy_media(m);
        }
        let gone: Vec<u64> = self
            .media
            .iter()
            .filter(|(id, t)| !atlas.media.values().any(|m| m.id == **id && (m.image.width, m.image.height) == t.size))
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            let m = self.media.remove(&id).unwrap();
            self.frames[fi].retired.push(m);
        }
        let fresh: Vec<&crate::Media> = atlas.media.values().filter(|m| self.media.get(&m.id).map_or(true, |t| t.version != m.version)).collect();
        if fresh.is_empty() {
            if atlas.media.is_empty() {
                if let Some(b) = self.frames[fi].media_staging.take() {
                    self.destroy_buffer(b);
                }
            }
            return Ok(());
        }
        let bytes: u64 = fresh.iter().map(|m| m.image.pixels.len() as u64).sum();
        if self.frames[fi].media_staging.as_ref().map_or(true, |b| b.size < bytes) {
            if let Some(old) = self.frames[fi].media_staging.take() {
                self.destroy_buffer(old);
            }
            self.frames[fi].media_staging = Some(self.create_buffer(bytes, vk::BufferUsageFlags::TRANSFER_SRC)?);
        }
        let mut at = 0;
        for m in fresh {
            let (w, h) = (m.image.width, m.image.height);
            let known = self.media.contains_key(&m.id);
            if !known {
                let (image, memory, view) = self.create_texture(w, h)?;
                let layouts = [self.set_layout];
                let set = self
                    .device
                    .allocate_descriptor_sets(&vk::DescriptorSetAllocateInfo::default().descriptor_pool(self.desc_pool).set_layouts(&layouts))
                    .map_err(vk_err("descriptor set"))?[0];
                self.point(set, view);
                self.media.insert(m.id, MediaTex { image, memory, view, set, size: (w, h), version: 0 });
            }
            let staging = self.frames[fi].media_staging.as_ref().unwrap();
            std::ptr::copy_nonoverlapping(m.image.pixels.as_ptr(), staging.ptr.add(at as usize), m.image.pixels.len());
            let t = self.media.get_mut(&m.id).unwrap();
            t.version = m.version;
            let image = t.image;
            self.record_copy(cmd, staging.buffer, at, image, known, (0, 0, w, h));
            at += m.image.pixels.len() as u64;
        }
        Ok(())
    }

    unsafe fn destroy_atlas(&mut self) {
        let d = &self.device;
        if self.atlas_view != vk::ImageView::null() {
            d.destroy_image_view(self.atlas_view, None);
            self.atlas_view = vk::ImageView::null();
        }
        if self.atlas_image != vk::Image::null() {
            d.destroy_image(self.atlas_image, None);
            self.atlas_image = vk::Image::null();
        }
        if self.atlas_memory != vk::DeviceMemory::null() {
            d.free_memory(self.atlas_memory, None);
            self.atlas_memory = vk::DeviceMemory::null();
        }
    }

    unsafe fn create_swapchain(&mut self) -> Result<(), String> {
        let caps = self
            .surface_fn
            .get_physical_device_surface_capabilities(self.physical, self.surface)
            .map_err(vk_err("surface caps"))?;
        let extent = if caps.current_extent.width != u32::MAX {
            caps.current_extent
        } else {
            vk::Extent2D {
                width: self.width.clamp(caps.min_image_extent.width, caps.max_image_extent.width),
                height: self.height.clamp(caps.min_image_extent.height, caps.max_image_extent.height),
            }
        };
        if extent.width == 0 || extent.height == 0 {
            // Minimised: try again later.
            self.needs_recreate = true;
            return Ok(());
        }
        let mut count = caps.min_image_count + 1;
        if caps.max_image_count > 0 {
            count = count.min(caps.max_image_count);
        }
        let old = self.swapchain.as_ref().map_or(vk::SwapchainKHR::null(), |s| s.swapchain);
        let composite = if caps.supported_composite_alpha.contains(vk::CompositeAlphaFlagsKHR::OPAQUE) {
            vk::CompositeAlphaFlagsKHR::OPAQUE
        } else if caps.supported_composite_alpha.contains(vk::CompositeAlphaFlagsKHR::INHERIT) {
            vk::CompositeAlphaFlagsKHR::INHERIT
        } else {
            vk::CompositeAlphaFlagsKHR::PRE_MULTIPLIED
        };
        let info = vk::SwapchainCreateInfoKHR::default()
            .surface(self.surface)
            .min_image_count(count)
            .image_format(self.format.format)
            .image_color_space(self.format.color_space)
            .image_extent(extent)
            .image_array_layers(1)
            .image_usage(vk::ImageUsageFlags::COLOR_ATTACHMENT)
            .image_sharing_mode(vk::SharingMode::EXCLUSIVE)
            .pre_transform(if caps.supported_transforms.contains(vk::SurfaceTransformFlagsKHR::IDENTITY) {
                vk::SurfaceTransformFlagsKHR::IDENTITY
            } else {
                caps.current_transform
            })
            .composite_alpha(composite)
            .present_mode(vk::PresentModeKHR::FIFO)
            .clipped(true)
            .old_swapchain(old);
        let swapchain = self.swapchain_fn.create_swapchain(&info, None).map_err(vk_err("swapchain"))?;
        if let Some(old) = self.swapchain.take() {
            self.destroy_swapchain(old);
        }
        let images = self.swapchain_fn.get_swapchain_images(swapchain).map_err(vk_err("swapchain images"))?;
        let mut sc = Swapchain { swapchain, views: Vec::new(), framebuffers: Vec::new(), render_finished: Vec::new(), extent };
        for img in images {
            let view = self
                .device
                .create_image_view(
                    &vk::ImageViewCreateInfo::default()
                        .image(img)
                        .view_type(vk::ImageViewType::TYPE_2D)
                        .format(self.format.format)
                        .subresource_range(color_range()),
                    None,
                )
                .map_err(vk_err("swapchain view"))?;
            sc.views.push(view);
            let att = [view];
            let fb = self
                .device
                .create_framebuffer(
                    &vk::FramebufferCreateInfo::default()
                        .render_pass(self.render_pass)
                        .attachments(&att)
                        .width(extent.width)
                        .height(extent.height)
                        .layers(1),
                    None,
                )
                .map_err(vk_err("framebuffer"))?;
            sc.framebuffers.push(fb);
            sc.render_finished.push(self.device.create_semaphore(&vk::SemaphoreCreateInfo::default(), None).map_err(vk_err("semaphore"))?);
        }
        self.swapchain = Some(sc);
        self.needs_recreate = false;
        Ok(())
    }

    unsafe fn destroy_swapchain(&self, sc: Swapchain) {
        for fb in sc.framebuffers {
            self.device.destroy_framebuffer(fb, None);
        }
        for v in sc.views {
            self.device.destroy_image_view(v, None);
        }
        for s in sc.render_finished {
            self.device.destroy_semaphore(s, None);
        }
        self.swapchain_fn.destroy_swapchain(sc.swapchain, None);
    }

    unsafe fn recreate(&mut self) -> Result<(), String> {
        self.device.device_wait_idle().map_err(vk_err("wait idle"))?;
        self.create_swapchain()
    }

    /// Record a copy of pixels into a texture (`known`: it has some already).
    unsafe fn record_copy(&self, cmd: vk::CommandBuffer, buffer: vk::Buffer, offset: u64, image: vk::Image, known: bool, (x0, y0, w, h): (u32, u32, u32, u32)) {
        let old_layout = if known { vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL } else { vk::ImageLayout::UNDEFINED };
        let to_dst = [vk::ImageMemoryBarrier::default()
            .old_layout(old_layout)
            .new_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .src_access_mask(vk::AccessFlags::SHADER_READ)
            .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(color_range())];
        self.device.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::TOP_OF_PIPE,
            vk::PipelineStageFlags::TRANSFER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &to_dst,
        );
        let copy = [vk::BufferImageCopy::default()
            .buffer_offset(offset)
            .buffer_row_length(w)
            .buffer_image_height(h)
            .image_subresource(vk::ImageSubresourceLayers { aspect_mask: vk::ImageAspectFlags::COLOR, mip_level: 0, base_array_layer: 0, layer_count: 1 })
            .image_offset(vk::Offset3D { x: x0 as i32, y: y0 as i32, z: 0 })
            .image_extent(vk::Extent3D { width: w, height: h, depth: 1 })];
        self.device.cmd_copy_buffer_to_image(cmd, buffer, image, vk::ImageLayout::TRANSFER_DST_OPTIMAL, &copy);
        let to_read = [vk::ImageMemoryBarrier::default()
            .old_layout(vk::ImageLayout::TRANSFER_DST_OPTIMAL)
            .new_layout(vk::ImageLayout::SHADER_READ_ONLY_OPTIMAL)
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_READ)
            .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
            .image(image)
            .subresource_range(color_range())];
        self.device.cmd_pipeline_barrier(
            cmd,
            vk::PipelineStageFlags::TRANSFER,
            vk::PipelineStageFlags::FRAGMENT_SHADER,
            vk::DependencyFlags::empty(),
            &[],
            &[],
            &to_read,
        );
    }

    /// Record the atlas upload for this frame. Returns whether an upload happened.
    unsafe fn record_atlas_upload(&mut self, cmd: vk::CommandBuffer, fi: usize, atlas: &mut Atlas) -> Result<(), String> {
        if self.atlas_size != atlas.size || self.atlas_image == vk::Image::null() {
            self.device.device_wait_idle().map_err(vk_err("wait idle"))?;
            self.create_atlas(atlas.size)?;
            self.atlas_generation = 0;
        }
        let full = self.atlas_generation != atlas.generation || !self.atlas_initialized;
        let region = if full { Some((0, 0, atlas.size, atlas.size)) } else { atlas.dirty };
        let Some((x0, y0, x1, y1)) = region else { return Ok(()) };
        if x1 <= x0 || y1 <= y0 {
            atlas.dirty = None;
            return Ok(());
        }
        let (w, h) = (x1 - x0, y1 - y0);
        let bytes = (w * h * 4) as u64;
        let need_new = self.frames[fi].staging.as_ref().map_or(true, |b| b.size < bytes);
        if need_new {
            if let Some(old) = self.frames[fi].staging.take() {
                self.destroy_buffer(old);
            }
            let size = bytes.max(1 << 20).next_power_of_two();
            self.frames[fi].staging = Some(self.create_buffer(size, vk::BufferUsageFlags::TRANSFER_SRC)?);
        }
        let staging = self.frames[fi].staging.as_ref().unwrap();
        for row in 0..h {
            let src = (((y0 + row) * atlas.size + x0) * 4) as usize;
            let dst = (row * w * 4) as usize;
            std::ptr::copy_nonoverlapping(atlas.pixels.as_ptr().add(src), staging.ptr.add(dst), (w * 4) as usize);
        }
        self.record_copy(cmd, staging.buffer, 0, self.atlas_image, self.atlas_initialized, (x0, y0, w, h));
        self.atlas_initialized = true;
        self.atlas_generation = atlas.generation;
        atlas.dirty = None;
        Ok(())
    }

    unsafe fn draw(&mut self, frame: &Frame, atlas: &mut Atlas) -> Result<(), String> {
        if self.needs_recreate || self.swapchain.is_none() {
            self.recreate()?;
            if self.swapchain.is_none() || self.needs_recreate {
                return Ok(());
            }
        }
        let fi = self.frame_index;
        let fence = self.frames[fi].fence;
        self.device.wait_for_fences(&[fence], true, u64::MAX).map_err(vk_err("wait fence"))?;

        let sc = self.swapchain.as_ref().unwrap();
        let (image_index, suboptimal) = match self.swapchain_fn.acquire_next_image(sc.swapchain, u64::MAX, self.frames[fi].image_available, vk::Fence::null()) {
            Ok(r) => r,
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => {
                self.needs_recreate = true;
                return Ok(());
            }
            Err(e) => return Err(format!("acquire: {e:?}")),
        };
        self.device.reset_fences(&[fence]).map_err(vk_err("reset fence"))?;

        // Instances.
        let bytes: &[u8] = bytemuck::cast_slice(&frame.instances);
        let need = (bytes.len() as u64).max(1024);
        if self.frames[fi].instances.as_ref().map_or(true, |b| b.size < need) {
            if let Some(old) = self.frames[fi].instances.take() {
                self.destroy_buffer(old);
            }
            let b = self.create_buffer(need.next_power_of_two(), vk::BufferUsageFlags::VERTEX_BUFFER)?;
            self.frames[fi].instances = Some(b);
        }
        let ib = self.frames[fi].instances.as_ref().unwrap();
        if !bytes.is_empty() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), ib.ptr, bytes.len());
        }
        let ib_buffer = ib.buffer;

        let cmd = self.frames[fi].cmd;
        self.device.reset_command_buffer(cmd, vk::CommandBufferResetFlags::empty()).map_err(vk_err("reset cmd"))?;
        self.device
            .begin_command_buffer(cmd, &vk::CommandBufferBeginInfo::default().flags(vk::CommandBufferUsageFlags::ONE_TIME_SUBMIT))
            .map_err(vk_err("begin cmd"))?;
        self.record_atlas_upload(cmd, fi, atlas)?;
        self.record_media(cmd, fi, atlas)?;

        let sc = self.swapchain.as_ref().unwrap();
        let extent = sc.extent;
        let clear = [vk::ClearValue { color: vk::ClearColorValue { float32: frame.clear } }];
        let rp_begin = vk::RenderPassBeginInfo::default()
            .render_pass(self.render_pass)
            .framebuffer(sc.framebuffers[image_index as usize])
            .render_area(vk::Rect2D { offset: vk::Offset2D { x: 0, y: 0 }, extent })
            .clear_values(&clear);
        let d = &self.device;
        d.cmd_begin_render_pass(cmd, &rp_begin, vk::SubpassContents::INLINE);
        d.cmd_bind_pipeline(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline);
        d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline_layout, 0, &[self.desc_set, self.desc_set], &[]);
        let mut bound = self.desc_set;
        let viewport = [vk::Viewport { x: 0.0, y: 0.0, width: extent.width as f32, height: extent.height as f32, min_depth: 0.0, max_depth: 1.0 }];
        d.cmd_set_viewport(cmd, 0, &viewport);
        // The frame was built for (frame.width, frame.height); map it onto the swapchain.
        let vp = [frame.width.max(1) as f32, frame.height.max(1) as f32];
        let push: &[u8] = bytemuck::cast_slice(&vp);
        d.cmd_push_constants(cmd, self.pipeline_layout, vk::ShaderStageFlags::VERTEX, 0, push);
        d.cmd_bind_vertex_buffers(cmd, 0, &[ib_buffer], &[0]);
        let sx = extent.width as f32 / vp[0];
        let sy = extent.height as f32 / vp[1];
        for b in &frame.batches {
            if b.count == 0 || b.scissor[2] <= 0 || b.scissor[3] <= 0 {
                continue;
            }
            let x = ((b.scissor[0] as f32 * sx) as i32).clamp(0, extent.width as i32);
            let y = ((b.scissor[1] as f32 * sy) as i32).clamp(0, extent.height as i32);
            let w = ((b.scissor[2] as f32 * sx).ceil() as u32).min(extent.width - x as u32);
            let h = ((b.scissor[3] as f32 * sy).ceil() as u32).min(extent.height - y as u32);
            if w == 0 || h == 0 {
                continue;
            }
            let own = self.media.get(&b.media).map_or(self.desc_set, |t| t.set);
            if own != bound {
                d.cmd_bind_descriptor_sets(cmd, vk::PipelineBindPoint::GRAPHICS, self.pipeline_layout, 1, &[own], &[]);
                bound = own;
            }
            d.cmd_set_scissor(cmd, 0, &[vk::Rect2D { offset: vk::Offset2D { x, y }, extent: vk::Extent2D { width: w, height: h } }]);
            d.cmd_draw(cmd, 4, b.count, 0, b.start);
        }
        d.cmd_end_render_pass(cmd);
        d.end_command_buffer(cmd).map_err(vk_err("end cmd"))?;

        let wait = [self.frames[fi].image_available];
        let stages = [vk::PipelineStageFlags::COLOR_ATTACHMENT_OUTPUT];
        let signal = [sc.render_finished[image_index as usize]];
        let cmds = [cmd];
        let submit = [vk::SubmitInfo::default().wait_semaphores(&wait).wait_dst_stage_mask(&stages).command_buffers(&cmds).signal_semaphores(&signal)];
        d.queue_submit(self.queue, &submit, fence).map_err(vk_err("submit"))?;

        let swapchains = [sc.swapchain];
        let indices = [image_index];
        let present = vk::PresentInfoKHR::default().wait_semaphores(&signal).swapchains(&swapchains).image_indices(&indices);
        match self.swapchain_fn.queue_present(self.queue, &present) {
            Ok(sub) => {
                if sub || suboptimal {
                    self.needs_recreate = true;
                }
            }
            Err(vk::Result::ERROR_OUT_OF_DATE_KHR) => self.needs_recreate = true,
            Err(e) => return Err(format!("present: {e:?}")),
        }
        self.frame_index = (fi + 1) % FRAMES_IN_FLIGHT;
        Ok(())
    }
}

fn color_range() -> vk::ImageSubresourceRange {
    vk::ImageSubresourceRange { aspect_mask: vk::ImageAspectFlags::COLOR, base_mip_level: 0, level_count: 1, base_array_layer: 0, layer_count: 1 }
}

impl Renderer for VkRenderer {
    fn name(&self) -> &'static str {
        "Vulkan"
    }

    fn resize(&mut self, width: u32, height: u32) {
        if width != self.width || height != self.height {
            self.width = width;
            self.height = height;
            self.needs_recreate = true;
        }
    }

    fn render(&mut self, frame: &Frame, atlas: &mut Atlas) -> Result<(), String> {
        unsafe { self.draw(frame, atlas) }
    }
}

impl Drop for VkRenderer {
    fn drop(&mut self) {
        unsafe {
            let _ = self.device.device_wait_idle();
            if let Some(sc) = self.swapchain.take() {
                self.destroy_swapchain(sc);
            }
            let frames = std::mem::take(&mut self.frames);
            for (_, m) in std::mem::take(&mut self.media) {
                self.destroy_media(m);
            }
            for f in frames {
                for m in f.retired {
                    self.destroy_media(m);
                }
                if let Some(b) = f.media_staging {
                    self.destroy_buffer(b);
                }
                if let Some(b) = f.instances {
                    self.destroy_buffer(b);
                }
                if let Some(b) = f.staging {
                    self.destroy_buffer(b);
                }
                self.device.destroy_semaphore(f.image_available, None);
                self.device.destroy_fence(f.fence, None);
            }
            self.destroy_atlas();
            let d = &self.device;
            d.destroy_sampler(self.sampler, None);
            d.destroy_descriptor_pool(self.desc_pool, None);
            d.destroy_command_pool(self.pool, None);
            d.destroy_pipeline(self.pipeline, None);
            d.destroy_pipeline_layout(self.pipeline_layout, None);
            d.destroy_descriptor_set_layout(self.set_layout, None);
            d.destroy_render_pass(self.render_pass, None);
            d.destroy_device(None);
            self.surface_fn.destroy_surface(self.surface, None);
            if self.owns_instance {
                self.instance.destroy_instance(None);
            }
        }
    }
}
