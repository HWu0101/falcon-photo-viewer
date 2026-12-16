//! THE BLUE GLOW ON NEW PHOTOS IN THE PASS (`Instance::glows`, `Style::glow_new`, `roll.wgsl` `glow_colour`): a new
//! photo's glow is drawn in the given blue, where the selection's is white; where a blue glow and a white one meet the
//! colour is theirs weighted by their strengths, the same whichever halo is drawn last; a tile's part-covered corner
//! pixels take the colour of the neighbour's glow that reaches them. A child module of `roll_pass.rs` (its device,
//! pages and read-back).
use super::*;

const BLUE: [f32; 4] = [63. / 255., 140. / 255., 1., 1.];

/// Two tiles 4 px apart at 100 %, each with a glow (`None`: no glow) of the selection's rest alpha, white or blue;
/// the picture through `with_glows` and the pass, read back.
fn two(d: &wgpu::Device, q: &wgpu::Queue, roll: &mut RollRenderer, binding: &falcon_gpu::roll::PageBinding,
    glows: [Option<bool>; 2]) -> (Vec<u8>, [u32; 2], [[f32; 4]; 2]) {
    let (w, h, gap) = (154., 102., 4.);
    let size = [40 * 2 + 2 * 154 + 4, 40 * 2 + 102];
    let mut tiles: Vec<Instance> = glows.iter().enumerate().map(|(n, glow)| Instance {
        cell: [40. + n as f32 * (w + gap), 40., w, h],
        photo: [0., 0., w, h],
        uv: [0., 0., 1., 1.],
        state: 2,
        edge: [0., 0., if glow.is_some() { 0.55 } else { 0. }, 0.],
        glows: u32::from(*glow == Some(true)),
        ..Default::default()
    }).collect();
    let cells = [tiles[0].cell, tiles[1].cell];
    let all = falcon_gpu::roll::with_glows(&mut tiles, 1.0);
    let mut enc = d.create_command_encoder(&Default::default());
    let out = roll.encode(q, &mut enc, size, Style { glow_new: BLUE, ..Default::default() }, &all, [Some(binding), None, None, None]).unwrap().clone();
    q.submit([enc.finish()]);
    (read(d, q, &out), size, cells)
}

/// THE ROW. Falsifiers: `roll.wgsl` `fs_halo`: return white whatever `glows` says (the gap is white); `roll.rs`
/// `with_glows`: leave the neighbours' bits out (the corner pixels facing a blue glow take it as white); `glow_colour`:
/// take this halo's own colour alone (the gap between a blue and a white glow is one colour or the other, by draw order).
#[test]
fn a_new_photo_s_glow_is_blue_and_meets_a_white_glow_by_strength() {
    if !hw_child::run_here(module_path!(), "a_new_photo_s_glow_is_blue_and_meets_a_white_glow_by_strength") {
        return;
    }
    let Some((d, q)) = device(false) else { return };
    let tex = pages(&d, &q);
    let mut roll = RollRenderer::new(&d);
    let binding = roll.bind_pages(&tex.create_view(&Default::default()));
    let px = |image: &[u8], size: [u32; 2], x: u32, y: u32| -> [u8; 4] {
        let i = ((y * size[0] + x) * 4) as usize;
        [image[i], image[i + 1], image[i + 2], image[i + 3]]
    };
    let blue = BLUE.map(|v| (v * 255.).round() as u8);
    // Two blue glows: every glowing pixel between and round them is the blue.
    let (image, size, cells) = two(&d, &q, &mut roll, &binding, [Some(true), Some(true)]);
    let gap_x = (cells[0][0] + cells[0][2]) as u32 + 2;
    let mid_y = 40 + 51;
    for (x, y, at) in [(gap_x, mid_y, "the gap"), (37, mid_y, "left of the first"), (gap_x, 38, "above the gap")] {
        let p = px(&image, size, x, y);
        assert!(p[3] > 8 && (0..3).all(|c| p[c].abs_diff(blue[c]) <= 2), "{at}: {p:?}, the blue {blue:?}");
    }
    // White glows stay white.
    let (image, size, _) = two(&d, &q, &mut roll, &binding, [Some(false), Some(false)]);
    let p = px(&image, size, gap_x, mid_y);
    assert_eq!(&p[..3], &[255, 255, 255], "two white glows: white in the gap");
    // A blue glow beside a white one of the same strength: in the middle of the gap, half way between.
    let (image, size, _) = two(&d, &q, &mut roll, &binding, [Some(true), Some(false)]);
    let p = px(&image, size, gap_x, mid_y);
    let half = |c: usize| ((u16::from(blue[c]) + 255) / 2) as u8;
    assert!((0..3).all(|c| p[c].abs_diff(half(c)) <= 24), "a blue and a white glow meet by strength: {p:?}");
    let (swapped, _, _) = two(&d, &q, &mut roll, &binding, [Some(false), Some(true)]);
    let q2 = px(&swapped, size, gap_x - 2, mid_y); // the gap is pixels 194 to 197: 197 mirrors 194
    let p2 = px(&image, size, gap_x + 1, mid_y);
    assert!((0..4).all(|c| p2[c].abs_diff(q2[c]) <= 2), "mirrored, the same colour (not the last halo's): {p2:?} {q2:?}");
    // The second tile without a glow of its own, beside a blue glow and beside a white one: its left corners' part-
    // covered pixels take the neighbour's glow's colour.
    let (lit_blue, size, cells) = two(&d, &q, &mut roll, &binding, [Some(true), None]);
    let (lit_white, _, _) = two(&d, &q, &mut roll, &binding, [Some(false), None]);
    let (bare, _, _) = two(&d, &q, &mut roll, &binding, [None, None]);
    let (x0, y0) = (cells[1][0] as u32, cells[1][1] as u32);
    let (mut corner, mut bluer) = (0, 0);
    for y in y0..y0 + 4 {
        for x in x0..x0 + 4 {
            // Only the pixels the tile covers in part (without any glow, its alpha is its coverage there).
            if !(1..255).contains(&px(&bare, size, x, y)[3]) { continue; }
            corner += 1;
            let (b, w) = (px(&lit_blue, size, x, y), px(&lit_white, size, x, y));
            if w[0] > b[0] + 10 { bluer += 1; }
        }
    }
    assert!(corner > 0 && bluer > 0, "the corner pixels facing a blue glow are bluer than facing a white one: {bluer} of {corner}");
}
