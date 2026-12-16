//! The lag round (1 December 2026): an animated GIF's frame is one picture for as long as the GIF plays. The renderer
//! keeps a picture's texture by its pixel buffer (the vendored renderer's `picture_cache.rs`), so a frame handed over
//! in a new buffer on every loop was uploaded on every loop.

use super::*;

fn pixels_at(image: &slint::Image) -> usize {
    image.to_rgba8().expect("a picture made from pixels").as_slice().as_ptr() as usize
}

/// FALSIFIER (run and seen red): `GifPlay::picture` making its picture on every call (`image_from_rgba` of the
/// frame's pixels, as before) fails "the first frame's second showing is another buffer".
#[test]
fn a_gif_frame_shown_on_a_later_loop_is_the_same_picture() {
    let frame = |v: u8| falcon_decode::AnimFrame { rgba: vec![v, v, v, 255, v, v, v, 255], delay_ms: 40 };
    let load = GifLoad::Ready { w: 2, h: 1, frames: vec![frame(10), frame(200)] };
    let mut play = GifPlay::from_load(0, 0, 0, 0, load, Instant::now());
    let first = play.picture();
    play.cur = 1;
    let second = play.picture();
    play.cur = 0;
    let again = play.picture();
    assert_eq!(pixels_at(&first), pixels_at(&again), "the first frame's second showing is another buffer");
    assert_ne!(pixels_at(&first), pixels_at(&second), "two frames share a buffer");
    let px = |image: &slint::Image| image.to_rgba8().unwrap().as_bytes().to_vec();
    assert_eq!(px(&again), vec![10, 10, 10, 255, 10, 10, 10, 255], "the first frame's pixels");
    assert_eq!(px(&second), vec![200, 200, 200, 255, 200, 200, 200, 255], "the second frame's pixels");
}
