use std::{collections::HashMap, sync::mpsc, time::Duration};

use wgpu::util::DeviceExt;

use crate::{
    camera::Camera,
    model::{Model, Texture, Vertex},
};

const OFFSCREEN_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;
const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4];

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct SceneUniform {
    view_projection: [[f32; 4]; 4],
    camera_position: [f32; 4],
}

pub struct GpuModel {
    meshes: Vec<GpuMesh>,
}

struct GpuMesh {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    index_count: u32,
    material: wgpu::BindGroup,
}

struct Pipelines {
    background: wgpu::RenderPipeline,
    model: wgpu::RenderPipeline,
    samples: u32,
}

struct Attachments {
    depth: wgpu::TextureView,
    multisampled_color: Option<wgpu::TextureView>,
}

struct OffscreenTarget {
    extent: wgpu::Extent3d,
    color: wgpu::Texture,
    view: wgpu::TextureView,
    attachments: Attachments,
    readback: wgpu::Buffer,
    row_bytes: u32,
    padded_row_bytes: u32,
}

struct SurfaceTarget {
    configuration: wgpu::SurfaceConfiguration,
    attachments: Attachments,
}

pub struct Renderer {
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    scene_uniform: wgpu::Buffer,
    scene_bind_group: wgpu::BindGroup,
    material_layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    default_material: wgpu::BindGroup,
    pipeline_layout: wgpu::PipelineLayout,
    shader: wgpu::ShaderModule,
    pipelines: HashMap<wgpu::TextureFormat, Pipelines>,
    offscreen: Option<OffscreenTarget>,
    surface: Option<SurfaceTarget>,
}

impl Renderer {
    pub fn new(
        instance: &wgpu::Instance,
        surface: Option<&wgpu::Surface<'_>>,
    ) -> Result<Self, String> {
        let (adapter, device, queue) = pollster::block_on(request_device(instance, surface))?;
        gpu_operation(&device, || {
            let scene_uniform = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Scene uniform"),
                size: size_of::<SceneUniform>() as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            let scene_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("Scene layout"),
                entries: &[wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: wgpu::BufferSize::new(size_of::<SceneUniform>() as u64),
                    },
                    count: None,
                }],
            });
            let scene_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("Scene binding"),
                layout: &scene_layout,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: scene_uniform.as_entire_binding(),
                }],
            });
            let material_layout =
                device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                    label: Some("Material layout"),
                    entries: &[
                        wgpu::BindGroupLayoutEntry {
                            binding: 0,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Texture {
                                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                                view_dimension: wgpu::TextureViewDimension::D2,
                                multisampled: false,
                            },
                            count: None,
                        },
                        wgpu::BindGroupLayoutEntry {
                            binding: 1,
                            visibility: wgpu::ShaderStages::FRAGMENT,
                            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                            count: None,
                        },
                    ],
                });
            let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("Material sampler"),
                address_mode_u: wgpu::AddressMode::Repeat,
                address_mode_v: wgpu::AddressMode::Repeat,
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                ..Default::default()
            });
            let default_material = create_material(
                &device,
                &queue,
                &material_layout,
                &sampler,
                extent(1, 1),
                &[255; 4],
            );
            let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("Preview pipeline layout"),
                bind_group_layouts: &[&scene_layout, &material_layout],
                push_constant_ranges: &[],
            });
            let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
                label: Some("Preview shaders"),
                source: wgpu::ShaderSource::Wgsl(include_str!("renderer/preview.wgsl").into()),
            });
            Self {
                adapter,
                device: device.clone(),
                queue,
                scene_uniform,
                scene_bind_group,
                material_layout,
                sampler,
                default_material,
                pipeline_layout,
                shader,
                pipelines: HashMap::new(),
                offscreen: None,
                surface: None,
            }
        })
    }

    pub fn upload(&self, model: &Model) -> Result<GpuModel, String> {
        let limits = self.device.limits();
        for (index, texture) in model.textures.iter().enumerate() {
            validate_texture(texture, limits.max_texture_dimension_2d)
                .map_err(|error| format!("纹理 {}：{error}", index + 1))?;
        }
        for (index, mesh) in model.meshes.iter().enumerate() {
            let vertices: &[u8] = bytemuck::cast_slice(&mesh.vertices);
            let indices: &[u8] = bytemuck::cast_slice(&mesh.indices);
            if vertices.len() as u64 > limits.max_buffer_size
                || indices.len() as u64 > limits.max_buffer_size
                || u32::try_from(mesh.indices.len()).is_err()
            {
                return Err(format!("网格 {} 超出 GPU 缓冲区限制", index + 1));
            }
            if !mesh.indices.len().is_multiple_of(3)
                || mesh
                    .indices
                    .iter()
                    .any(|&vertex| vertex as usize >= mesh.vertices.len())
            {
                return Err(format!("网格 {} 的三角形索引无效", index + 1));
            }
            if mesh
                .texture
                .is_some_and(|index| index >= model.textures.len())
            {
                return Err(format!("网格 {} 引用了不存在的纹理", index + 1));
            }
        }

        gpu_operation(&self.device, || {
            let materials: Vec<_> = model
                .textures
                .iter()
                .map(|texture| {
                    create_material(
                        &self.device,
                        &self.queue,
                        &self.material_layout,
                        &self.sampler,
                        extent(texture.width, texture.height),
                        &texture.rgba,
                    )
                })
                .collect();
            let meshes = model
                .meshes
                .iter()
                .filter(|mesh| !mesh.indices.is_empty())
                .map(|mesh| GpuMesh {
                    vertices: self
                        .device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("Mesh vertices"),
                            contents: bytemuck::cast_slice(&mesh.vertices),
                            usage: wgpu::BufferUsages::VERTEX,
                        }),
                    indices: self
                        .device
                        .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                            label: Some("Mesh indices"),
                            contents: bytemuck::cast_slice(&mesh.indices),
                            usage: wgpu::BufferUsages::INDEX,
                        }),
                    index_count: mesh.indices.len() as u32,
                    material: mesh
                        .texture
                        .map(|index| &materials[index])
                        .unwrap_or(&self.default_material)
                        .clone(),
                })
                .collect();
            GpuModel { meshes }
        })
    }

    pub fn render(
        &mut self,
        model: &GpuModel,
        camera: &Camera,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, String> {
        let size = self.checked_extent(width, height)?;
        self.prepare_pipelines(OFFSCREEN_FORMAT)?;
        let pipelines = &self.pipelines[&OFFSCREEN_FORMAT];
        if self
            .offscreen
            .as_ref()
            .is_none_or(|target| target.extent != size)
        {
            self.offscreen = Some(OffscreenTarget::new(&self.device, size, pipelines.samples)?);
        }
        let target = self.offscreen.as_ref().ok_or("缺少离屏渲染目标")?;
        let submission = gpu_operation(&self.device, || {
            self.update_camera(camera, size);
            let mut encoder = self.encoder();
            self.draw(
                &mut encoder,
                &target.view,
                &target.attachments,
                pipelines,
                model,
            );
            encoder.copy_texture_to_buffer(
                target.color.as_image_copy(),
                wgpu::TexelCopyBufferInfo {
                    buffer: &target.readback,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(target.padded_row_bytes),
                        rows_per_image: Some(height),
                    },
                },
                size,
            );
            self.queue.submit([encoder.finish()])
        })?;
        target.read_pixels(&self.device, submission)
    }

    pub fn present(
        &mut self,
        surface: &wgpu::Surface<'_>,
        model: &GpuModel,
        camera: &Camera,
        width: u32,
        height: u32,
    ) -> Result<(), String> {
        if width == 0 || height == 0 {
            return Ok(());
        }
        let size = self.checked_extent(width, height)?;
        if self.surface.as_ref().is_none_or(|target| {
            target.configuration.width != width || target.configuration.height != height
        }) {
            self.configure_surface(surface, size)?;
        }
        let frame = match surface.get_current_texture() {
            Err(wgpu::SurfaceError::Lost | wgpu::SurfaceError::Outdated) => {
                self.configure_surface(surface, size)?;
                surface.get_current_texture()
            }
            result => result,
        };
        let frame = match frame {
            Ok(frame) => frame,
            Err(wgpu::SurfaceError::Timeout) => return Ok(()),
            Err(error) => {
                self.surface = None;
                return Err(format!("无法获取窗口帧：{error}"));
            }
        };
        let target = self.surface.as_ref().ok_or("缺少窗口渲染目标")?;
        let pipelines = &self.pipelines[&target.configuration.format];
        let suboptimal = frame.suboptimal;
        gpu_operation(&self.device, || {
            let view = frame
                .texture
                .create_view(&wgpu::TextureViewDescriptor::default());
            self.update_camera(camera, size);
            let mut encoder = self.encoder();
            self.draw(&mut encoder, &view, &target.attachments, pipelines, model);
            self.queue.submit([encoder.finish()]);
            frame.present();
        })?;
        if suboptimal {
            self.surface = None;
        }
        Ok(())
    }

    fn checked_extent(&self, width: u32, height: u32) -> Result<wgpu::Extent3d, String> {
        let maximum = self.device.limits().max_texture_dimension_2d;
        if width == 0 || height == 0 || width > maximum || height > maximum {
            return Err(format!(
                "渲染尺寸 {width} × {height} 超出范围（1 至 {maximum}）"
            ));
        }
        Ok(extent(width, height))
    }

    fn configure_surface(
        &mut self,
        surface: &wgpu::Surface<'_>,
        size: wgpu::Extent3d,
    ) -> Result<(), String> {
        self.surface = None;
        let mut configuration = surface
            .get_default_config(&self.adapter, size.width, size.height)
            .ok_or("当前 GPU 不支持窗口渲染")?;
        if let Some(format) = surface
            .get_capabilities(&self.adapter)
            .formats
            .into_iter()
            .find(|format| format.is_srgb())
        {
            configuration.format = format;
        }
        self.prepare_pipelines(configuration.format)?;
        let samples = self.pipelines[&configuration.format].samples;
        let attachments = gpu_operation(&self.device, || {
            surface.configure(&self.device, &configuration);
            Attachments::new(&self.device, size, configuration.format, samples)
        })?;
        self.surface = Some(SurfaceTarget {
            configuration,
            attachments,
        });
        Ok(())
    }

    fn prepare_pipelines(&mut self, format: wgpu::TextureFormat) -> Result<(), String> {
        if self.pipelines.contains_key(&format) {
            return Ok(());
        }
        let format_flags = |format: wgpu::TextureFormat| {
            self.adapter.get_texture_format_features(format).flags
                & format
                    .guaranteed_format_features(self.device.features())
                    .flags
        };
        let multisample = wgpu::TextureFormatFeatureFlags::MULTISAMPLE_X4;
        let resolve = wgpu::TextureFormatFeatureFlags::MULTISAMPLE_RESOLVE;
        let samples = if format_flags(format).contains(multisample | resolve)
            && format_flags(DEPTH_FORMAT).contains(multisample)
        {
            4
        } else {
            1
        };
        let pipelines = gpu_operation(&self.device, || Pipelines {
            background: self.create_pipeline(format, samples, false),
            model: self.create_pipeline(format, samples, true),
            samples,
        })?;
        self.pipelines.insert(format, pipelines);
        Ok(())
    }

    fn create_pipeline(
        &self,
        format: wgpu::TextureFormat,
        samples: u32,
        model: bool,
    ) -> wgpu::RenderPipeline {
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: size_of::<Vertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &VERTEX_ATTRIBUTES,
        };
        let (label, vertex_entry, fragment_entry, buffers) = if model {
            (
                "Model pipeline",
                "model_vertex",
                "model_fragment",
                std::slice::from_ref(&vertex_layout),
            )
        } else {
            (
                "Background pipeline",
                "background_vertex",
                "background_fragment",
                &[][..],
            )
        };
        let manual_srgb = if format.is_srgb() { 0.0 } else { 1.0 };
        self.device
            .create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&self.pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &self.shader,
                    entry_point: Some(vertex_entry),
                    compilation_options: Default::default(),
                    buffers,
                },
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: model,
                    depth_compare: if model {
                        wgpu::CompareFunction::LessEqual
                    } else {
                        wgpu::CompareFunction::Always
                    },
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState {
                    count: samples,
                    ..Default::default()
                },
                fragment: Some(wgpu::FragmentState {
                    module: &self.shader,
                    entry_point: Some(fragment_entry),
                    compilation_options: wgpu::PipelineCompilationOptions {
                        constants: &[("manual_srgb", manual_srgb)],
                        ..Default::default()
                    },
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend: model.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview: None,
                cache: None,
            })
    }

    fn update_camera(&self, camera: &Camera, size: wgpu::Extent3d) {
        let uniform = SceneUniform {
            view_projection: camera
                .view_projection(size.width as f32 / size.height as f32)
                .to_cols_array_2d(),
            camera_position: camera.position().extend(0.0).to_array(),
        };
        self.queue
            .write_buffer(&self.scene_uniform, 0, bytemuck::bytes_of(&uniform));
    }

    fn encoder(&self) -> wgpu::CommandEncoder {
        self.device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("Preview frame"),
            })
    }

    fn draw(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        attachments: &Attachments,
        pipelines: &Pipelines,
        model: &GpuModel,
    ) {
        let (color_view, resolve_target, store) = match &attachments.multisampled_color {
            Some(multisampled) => (multisampled, Some(view), wgpu::StoreOp::Discard),
            None => (view, None, wgpu::StoreOp::Store),
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("Preview render pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color_view,
                depth_slice: None,
                resolve_target,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &attachments.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
        });
        pass.set_pipeline(&pipelines.background);
        pass.set_bind_group(0, &self.scene_bind_group, &[]);
        pass.set_bind_group(1, &self.default_material, &[]);
        pass.draw(0..3, 0..1);
        pass.set_pipeline(&pipelines.model);
        for mesh in &model.meshes {
            pass.set_bind_group(1, &mesh.material, &[]);
            pass.set_vertex_buffer(0, mesh.vertices.slice(..));
            pass.set_index_buffer(mesh.indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.draw_indexed(0..mesh.index_count, 0, 0..1);
        }
    }
}

impl Attachments {
    fn new(
        device: &wgpu::Device,
        size: wgpu::Extent3d,
        format: wgpu::TextureFormat,
        samples: u32,
    ) -> Self {
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let depth = create_texture(device, "Preview depth", size, DEPTH_FORMAT, samples, usage)
            .create_view(&wgpu::TextureViewDescriptor::default());
        let multisampled_color = (samples > 1).then(|| {
            create_texture(
                device,
                "Multisampled preview color",
                size,
                format,
                samples,
                usage,
            )
            .create_view(&wgpu::TextureViewDescriptor::default())
        });
        Self {
            depth,
            multisampled_color,
        }
    }
}

impl OffscreenTarget {
    fn new(device: &wgpu::Device, size: wgpu::Extent3d, samples: u32) -> Result<Self, String> {
        let row_bytes = size.width * 4;
        let alignment = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_row_bytes = row_bytes.div_ceil(alignment) * alignment;
        let buffer_size = u64::from(padded_row_bytes) * u64::from(size.height);
        if buffer_size > device.limits().max_buffer_size || usize::try_from(buffer_size).is_err() {
            return Err("预览尺寸超出 GPU 回读缓冲区限制".into());
        }
        gpu_operation(device, || {
            let color = create_texture(
                device,
                "Offscreen preview color",
                size,
                OFFSCREEN_FORMAT,
                1,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            );
            let view = color.create_view(&wgpu::TextureViewDescriptor::default());
            let attachments = Attachments::new(device, size, OFFSCREEN_FORMAT, samples);
            let readback = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("Preview readback"),
                size: buffer_size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            Self {
                extent: size,
                color,
                view,
                attachments,
                readback,
                row_bytes,
                padded_row_bytes,
            }
        })
    }

    fn read_pixels(
        &self,
        device: &wgpu::Device,
        submission: wgpu::SubmissionIndex,
    ) -> Result<Vec<u8>, String> {
        let row_bytes = self.row_bytes as usize;
        let mut rgba = Vec::new();
        rgba.try_reserve_exact(row_bytes * self.extent.height as usize)
            .map_err(|error| format!("无法分配预览像素缓冲区：{error}"))?;
        let slice = self.readback.slice(..);
        let (sender, receiver) = mpsc::sync_channel(1);
        slice.map_async(wgpu::MapMode::Read, move |result| {
            let _ = sender.send(result);
        });
        let mapped = device
            .poll(wgpu::PollType::WaitForSubmissionIndex(submission))
            .map_err(|error| format!("等待 GPU 绘制失败：{error}"))
            .and_then(|_| {
                receiver
                    .recv_timeout(Duration::from_secs(5))
                    .map_err(|error| format!("等待预览像素失败：{error}"))?
                    .map_err(|error| format!("无法读取预览像素：{error}"))
            });
        if let Err(error) = mapped {
            self.readback.unmap();
            return Err(error);
        }
        {
            let pixels = slice.get_mapped_range();
            for row in pixels.chunks_exact(self.padded_row_bytes as usize) {
                rgba.extend_from_slice(&row[..row_bytes]);
            }
        }
        self.readback.unmap();
        Ok(rgba)
    }
}

async fn request_device(
    instance: &wgpu::Instance,
    surface: Option<&wgpu::Surface<'_>>,
) -> Result<(wgpu::Adapter, wgpu::Device, wgpu::Queue), String> {
    let mut errors = Vec::new();
    for (power_preference, force_fallback_adapter) in [
        (wgpu::PowerPreference::HighPerformance, false),
        (wgpu::PowerPreference::LowPower, false),
        (wgpu::PowerPreference::LowPower, true),
    ] {
        let adapter = match instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference,
                force_fallback_adapter,
                compatible_surface: surface,
            })
            .await
        {
            Ok(adapter) => adapter,
            Err(error) => {
                errors.push(error.to_string());
                continue;
            }
        };
        let required_limits = wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits());
        match adapter
            .request_device(&wgpu::DeviceDescriptor {
                label: Some("Winc 3D device"),
                required_limits,
                ..Default::default()
            })
            .await
        {
            Ok((device, queue)) => return Ok((adapter, device, queue)),
            Err(error) => errors.push(format!("{}：{error}", adapter.get_info().name)),
        }
    }
    Err(format!("无法初始化 GPU：{}", errors.join("；")))
}

fn gpu_operation<T>(device: &wgpu::Device, operation: impl FnOnce() -> T) -> Result<T, String> {
    device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
    device.push_error_scope(wgpu::ErrorFilter::Internal);
    device.push_error_scope(wgpu::ErrorFilter::Validation);
    let result = operation();
    let validation = pollster::block_on(device.pop_error_scope());
    let internal = pollster::block_on(device.pop_error_scope());
    let memory = pollster::block_on(device.pop_error_scope());
    match memory.or(internal).or(validation) {
        Some(error) => Err(format!("GPU 操作失败：{error}")),
        None => Ok(result),
    }
}

fn extent(width: u32, height: u32) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width,
        height,
        depth_or_array_layers: 1,
    }
}

fn validate_texture(texture: &Texture, maximum: u32) -> Result<(), String> {
    if texture.width == 0
        || texture.height == 0
        || texture.width > maximum
        || texture.height > maximum
    {
        return Err(format!("尺寸超出范围（1 至 {maximum}）"));
    }
    let length = u64::from(texture.width) * u64::from(texture.height) * 4;
    if texture.rgba.len() as u64 != length {
        return Err("RGBA 像素数据长度不匹配".into());
    }
    Ok(())
}

fn create_texture(
    device: &wgpu::Device,
    label: &str,
    size: wgpu::Extent3d,
    format: wgpu::TextureFormat,
    sample_count: u32,
    usage: wgpu::TextureUsages,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size,
        mip_level_count: 1,
        sample_count,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

fn create_material(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    sampler: &wgpu::Sampler,
    size: wgpu::Extent3d,
    data: &[u8],
) -> wgpu::BindGroup {
    let texture = create_texture(
        device,
        "Material base color",
        size,
        wgpu::TextureFormat::Rgba8UnormSrgb,
        1,
        wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
    );
    queue.write_texture(
        texture.as_image_copy(),
        data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(size.width * 4),
            rows_per_image: Some(size.height),
        },
        size,
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("Material binding"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}
