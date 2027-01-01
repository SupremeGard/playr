use gpui_kit::{Bounds, DevicePixels, Pixels, Window, size};
use gpui_wgpu::wgpu;
use gpui_wgpu::{WgpuContext, WgpuDynamicTexture, wgpu_context};

use super::sizing::FrameLayout;

const BLIT_SHADER: &str = "
struct VertexOutput {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
}

@group(0) @binding(0) var frame_texture: texture_2d<f32>;
@group(0) @binding(1) var frame_sampler: sampler;

@vertex
fn vs_main(@builtin(vertex_index) vertex_index: u32) -> VertexOutput {
    var positions = array<vec2<f32>, 3>(
        vec2<f32>(-1.0, -1.0),
        vec2<f32>(3.0, -1.0),
        vec2<f32>(-1.0, 3.0),
    );
    let position = positions[vertex_index];
    var output: VertexOutput;
    output.position = vec4<f32>(position, 0.0, 1.0);
    output.uv = vec2<f32>(position.x * 0.5 + 0.5, 0.5 - position.y * 0.5);
    return output;
}

@fragment
fn fs_bgra(input: VertexOutput) -> @location(0) vec4<f32> {
    let frame = textureSample(frame_texture, frame_sampler, input.uv);
    return vec4<f32>(frame.rgb, 1.0);
}

@fragment
fn fs_rgba(input: VertexOutput) -> @location(0) vec4<f32> {
    let frame = textureSample(frame_texture, frame_sampler, input.uv);
    return vec4<f32>(frame.bgr, 1.0);
}
";

const fn fragment_entry_point(format: wgpu::TextureFormat) -> Option<&'static str> {
    match format {
        wgpu::TextureFormat::Bgra8Unorm => Some("fs_bgra"),
        wgpu::TextureFormat::Rgba8Unorm => Some("fs_rgba"),
        _ => None,
    }
}

const fn frame_extent(layout: FrameLayout) -> wgpu::Extent3d {
    wgpu::Extent3d {
        width: layout.width(),
        height: layout.height(),
        depth_or_array_layers: 1,
    }
}

fn validate_frame_length(layout: FrameLayout, len: usize) -> Result<(), String> {
    if len != layout.frame_bytes() {
        return Err(format!(
            "native video frame is {len} bytes, expected {}",
            layout.frame_bytes()
        ));
    }
    Ok(())
}

pub(crate) struct GpuVideoTexture {
    context: WgpuContext,
    target: WgpuDynamicTexture,
    staging: wgpu::Texture,
    bind_group: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    layout: FrameLayout,
}

impl GpuVideoTexture {
    pub(crate) fn new(window: &mut Window, layout: FrameLayout) -> Result<Self, String> {
        let context = wgpu_context().ok_or_else(|| "wgpu context is unavailable".to_string())?;
        if context.device_lost() {
            return Err("wgpu device is lost".to_string());
        }
        let format = context.color_texture_format();
        let entry_point = fragment_entry_point(format)
            .ok_or_else(|| format!("unsupported dynamic texture format {format:?}"))?;
        let extent = frame_extent(layout);
        let max_dimension = context.device.limits().max_texture_dimension_2d;
        if layout.width() > max_dimension || layout.height() > max_dimension {
            return Err(format!(
                "native video target {}x{} exceeds the GPU texture limit {max_dimension}",
                layout.width(),
                layout.height()
            ));
        }
        let target = context
            .create_dynamic_texture(size(
                DevicePixels(layout.width_i32()),
                DevicePixels(layout.height_i32()),
            ))
            .map_err(|error| error.to_string())?;
        let device = &context.device;
        let staging = create_staging_texture(device, format, extent);
        let staging_view = staging.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = create_sampler(device);
        let (bind_group_layout, pipeline) = create_pipeline(device, format, entry_point);
        let bind_group = create_bind_group(device, &bind_group_layout, &staging_view, &sampler);
        let texture = Self {
            context,
            target,
            staging,
            bind_group,
            pipeline,
            layout,
        };
        texture.clear(window)?;
        Ok(texture)
    }

    pub(crate) fn upload(&self, window: &mut Window, pixels: &[u8]) -> Result<(), String> {
        if self.context.device_lost() {
            return Err("wgpu device is lost".to_string());
        }
        validate_frame_length(self.layout, pixels.len())?;
        let extent = frame_extent(self.layout);
        let device = &self.context.device;
        let queue = &self.context.queue;
        let staging = &self.staging;
        let pipeline = &self.pipeline;
        let bind_group = &self.bind_group;
        self.target
            .render(window, |view| {
                queue.write_texture(
                    wgpu::TexelCopyTextureInfo {
                        texture: staging,
                        mip_level: 0,
                        origin: wgpu::Origin3d::ZERO,
                        aspect: wgpu::TextureAspect::All,
                    },
                    pixels,
                    wgpu::TexelCopyBufferLayout {
                        offset: 0,
                        bytes_per_row: Some(self.layout.stride_u32()),
                        rows_per_image: None,
                    },
                    extent,
                );
                draw_frame(device, queue, pipeline, bind_group, view);
                Ok(())
            })
            .map_err(|error| error.to_string())
    }

    pub(crate) const fn layout(&self) -> FrameLayout {
        self.layout
    }

    pub(crate) fn paint(&self, window: &mut Window, bounds: Bounds<Pixels>) -> Result<(), String> {
        self.target
            .paint(window, bounds)
            .map_err(|error| error.to_string())
    }

    fn clear(&self, window: &mut Window) -> Result<(), String> {
        let device = &self.context.device;
        let queue = &self.context.queue;
        self.target
            .render(window, |view| {
                let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("native_video_clear"),
                });
                encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("native_video_clear"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view,
                        resolve_target: None,
                        depth_slice: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    ..Default::default()
                });
                queue.submit([encoder.finish()]);
                Ok(())
            })
            .map_err(|error| error.to_string())
    }
}

fn create_staging_texture(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    extent: wgpu::Extent3d,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("native_video_staging"),
        size: extent,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    })
}

fn create_sampler(device: &wgpu::Device) -> wgpu::Sampler {
    device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("native_video_blit_sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        address_mode_w: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    })
}

fn create_pipeline(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    entry_point: &'static str,
) -> (wgpu::BindGroupLayout, wgpu::RenderPipeline) {
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("native_video_blit_layout"),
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
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("native_video_blit_shader"),
        source: wgpu::ShaderSource::Wgsl(BLIT_SHADER.into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("native_video_blit_pipeline_layout"),
        bind_group_layouts: &[Some(&layout)],
        immediate_size: 0,
    });
    let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("native_video_blit_pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs_main"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(entry_point),
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        multiview_mask: None,
        cache: None,
    });
    (layout, pipeline)
}

fn create_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    view: &wgpu::TextureView,
    sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("native_video_blit_bind_group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
        ],
    })
}

fn draw_frame(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    pipeline: &wgpu::RenderPipeline,
    bind_group: &wgpu::BindGroup,
    view: &wgpu::TextureView,
) {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("native_video_blit"),
    });
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("native_video_blit"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind_group, &[]);
        pass.draw(0..3, 0..1);
    }
    queue.submit([encoder.finish()]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fragment_entry_point_matches_supported_formats() {
        assert_eq!(
            fragment_entry_point(wgpu::TextureFormat::Bgra8Unorm),
            Some("fs_bgra")
        );
        assert_eq!(
            fragment_entry_point(wgpu::TextureFormat::Rgba8Unorm),
            Some("fs_rgba")
        );
        assert_eq!(
            fragment_entry_point(wgpu::TextureFormat::Bgra8UnormSrgb),
            None
        );
        assert_eq!(fragment_entry_point(wgpu::TextureFormat::R8Unorm), None);
    }

    #[test]
    fn selected_entry_points_exist_in_shader() {
        assert!(BLIT_SHADER.contains("fn vs_main("));
        for format in [
            wgpu::TextureFormat::Bgra8Unorm,
            wgpu::TextureFormat::Rgba8Unorm,
        ] {
            let entry_point = fragment_entry_point(format).expect("supported format");
            assert!(
                BLIT_SHADER.contains(&format!("fn {entry_point}(")),
                "shader must define {entry_point}"
            );
        }
    }

    #[test]
    fn frame_extent_and_length_match_layout() {
        let layout =
            FrameLayout::from_logical_area(1920.0, 1080.0, 2.0).expect("4K target layout is valid");
        let extent = frame_extent(layout);
        assert_eq!(extent.width, 3840);
        assert_eq!(extent.height, 2160);
        assert_eq!(extent.depth_or_array_layers, 1);
        assert_eq!(layout.stride_u32(), 3840 * 4);
        assert!(validate_frame_length(layout, layout.frame_bytes()).is_ok());
        assert_eq!(
            validate_frame_length(layout, layout.frame_bytes() - 1),
            Err(format!(
                "native video frame is {} bytes, expected {}",
                layout.frame_bytes() - 1,
                layout.frame_bytes()
            ))
        );
    }

    #[test]
    fn frame_layout_pads_rows_to_the_sw_alignment() {
        let layout =
            FrameLayout::from_logical_area(500.0, 100.0, 1.0).expect("target layout is valid");
        assert_eq!(layout.stride_u32(), 2048);
        assert_eq!(layout.frame_bytes(), 2048 * 100);
        assert_eq!(layout.stride_u32() % 64, 0);
    }
}
