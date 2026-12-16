//! B4 (19 November 2026): the two calls of the top-edge lane (`stage_look_topfade.rs`) that read the soft top edge: the
//! rectangle a panel's top edge pushes, and the fade pass with both strips. The lane's reference frames are drawn from
//! the tree before the top edge with this file's earlier form (no top edge pushed, the bottom strip alone), so that the
//! lane itself is the same in both.

use super::*;

/// The rectangle the panel's list TOP edge pushes this frame (window logical px; empty while it is not shown). `band`:
/// 0 Settings, 1 the Review panel, 2 the notifications panel.
pub fn top_geo(ui: &MainWindow, band: u32) -> falcon_ui::GlassRect {
    match band {
        0 => ui.get_glass_geo_settopfade(),
        1 => ui.get_glass_geo_seltopfade(),
        _ => ui.get_glass_geo_evtopfade(),
    }
}

/// A panel's list edges in one pass, as `glass_backdrop`'s hook writes them: (canvas rows, place in the fade texture).
pub fn encode(
    fade: &mut falcon_gpu::list_fade::ListFade,
    queue: &wgpu::Queue,
    enc: &mut wgpu::CommandEncoder,
    canvas: &wgpu::Texture,
    tex: &wgpu::Texture,
    bottom: Option<([u32; 4], [u32; 2])>,
    top: Option<([u32; 4], [u32; 2])>,
) {
    use falcon_gpu::list_fade::Strip;
    let strips: Vec<Strip> =
        bottom.map(|(src, dst)| Strip { src, dst, top: false }).into_iter().chain(top.map(|(src, dst)| Strip { src, dst, top: true })).collect();
    fade.encode_strips(queue, enc, canvas, tex, &strips).expect("the list's edges");
}
