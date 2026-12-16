//! The package proof draws the real Settings panel and interface on an independent DX12 device.
use super::*;

pub(super) fn run() {
    use wgpu::hal::dx12::{shipped, startup_trace};
    if let Some(path) = std::env::var_os("FALCON_PACKAGE_SHADER_OUTPUT") {
        shipped::capture_to(path.into()).unwrap();
    }
    startup_trace::observe_stages(|_, _, source, entry, _, _| {
        if entry == "exact_text" {
            std::fs::write("request.hlsl", source).unwrap();
        }
    });
    let trace = startup_trace::Scope::begin();
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::DX12;
    desc.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
    let gpu = gpu_on(desc).expect("the shader proof needs a DirectX 12 device");
    slint::platform::set_platform(Box::new(HeadlessPlatform)).expect("offscreen platform");
    let ([still, scrolled], _) = stage_look_panel::clipped_window(&gpu, 1.0, true);
    reference_frame("settings", &still);
    reference_frame("scrolled", &scrolled);
    single_character(&gpu);
    let stats = trace.finish();
    assert_eq!(stats.compiler.as_deref(), Some("fxc:d3dcompiler_47.dll"));
    println!(
        "shader proof: compiled={} shipped={}",
        stats.stages - stats.shipped,
        stats.shipped
    );
}

/// A one-pixel draw changes one digit in its generated fragment shader.
fn single_character(gpu: &Gpu) {
    let changed = std::env::var_os("FALCON_SHADER_CHANGED").is_some();
    let digit = if changed { 3 } else { 2 };
    let source = format!(
        "@vertex fn vs(@builtin(vertex_index) i: u32) -> @builtin(position) vec4f {{
        return vec4f(f32(i & 1u) * 4.0 - 1.0, f32(i >> 1u) * 4.0 - 1.0, 0.0, 1.0);
    }}
    @fragment fn exact_text() -> @location(0) vec4f {{ return vec4f(0.{digit}, 0.0, 0.0, 1.0); }}"
    );
    let d = &gpu.device;
    let module = d.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("one character"),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let pipeline = d.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: None,
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("exact_text"),
            compilation_options: Default::default(),
            targets: &[Some(format.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let target = d.create_texture(&wgpu::TextureDescriptor {
        label: None,
        size: wgpu::Extent3d {
            width: 1,
            height: 1,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let mut encoder = d.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&pipeline);
        pass.draw(0..3, 0..1);
    }
    gpu.queue.submit([encoder.finish()]);
    let px = read_rgba(gpu, &target);
    if changed {
        assert!(matches!(px.as_slice(), [76 | 77, 0, 0, 255]));
    } else {
        assert_eq!(px, [51, 0, 0, 255]);
    }
    std::fs::write("pixel.rgba", px).unwrap();
}
