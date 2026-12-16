//! THE LAG ROUND (1 December 2026): one texture on the graphics card for each run-time picture, shared by every element
//! that shows it and kept a while after the last let go (`vendor/i-slint-renderer-femtovg/picture_cache.rs`), on a real
//! GPU, headless, on Vulkan and on DirectX 12.
//!
//! A run-time picture is an image made from pixels in memory (`Image::from_rgba8`): every thumbnail and cover Falcon
//! shows. Slint gives it no cache key, so upstream uploaded a texture for each ELEMENT that showed it: an element made
//! again, a list rebuilt and a strip whose every tile takes its neighbour's picture each uploaded again what was on the
//! card a frame earlier. Two windows play the same steps here, one this way and one upstream's
//! (`set_shared_pictures(false)`):
//! - every frame is the same, byte for byte (nothing drawn changes);
//! - a second element showing the same buffer, an element made again, a list made again with the same pictures and a
//!   strip stepped by one upload nothing (the step uploads the one entering picture);
//! - a buffer that was freed and a new one at the same address never show the old picture;
//! - what is kept for pictures no element shows stays within its budget, the oldest let go first, and
//!   `release_kept_graphics` lets go of all of it;
//! - a picture whose buffer nobody but the cache holds any more is not kept (an animated picture that was left, a
//!   picture unpacked anew for each showing), and one the application still holds is kept as before;
//! - a release asked for while a frame is being drawn is done after that frame's flush.
//!
//! A process of its own, because it installs its own Slint platform.

#[path = "../../crates/test-support/hw_child.rs"]
mod hw_child;
#[path = "headless.rs"]
mod headless;

use std::rc::Rc;

use headless::{gpu_for, inst, platform, Gpu, Inst};
use i_slint_renderer_femtovg::{
    pictures_created, pictures_kept_bytes, pictures_live_bytes, pictures_shared, release_kept_graphics, set_picture_keep_bytes,
    set_shared_pictures,
};
use slint::wgpu_29::wgpu;
use slint::{Image, Model, ModelRc, Rgba8Pixel, SharedPixelBuffer, VecModel};

slint::slint! {
    // A strip of tiles as Falcon's are (each picture under a clip with a radius), and one picture shown by up to four
    // elements: two plain, one sampled by the nearest pixel, one tinted.
    export component Pictures inherits Window {
        in property <[image]> pics;
        in property <image> one;
        in property <bool> show-a;
        in property <bool> show-b;
        in property <bool> show-sharp;
        in property <bool> show-tint;
        background: #182028;
        for p[i] in root.pics: Rectangle {
            x: 8px + mod(i, 8) * 46px;
            y: 8px + floor(i / 8) * 36px;
            width: 40px;
            height: 30px;
            border-radius: 4px;
            clip: true;
            Image { width: 100%; height: 100%; source: p; image-fit: cover; }
        }
        if root.show-a: Image { x: 8px; y: 130px; width: 64px; height: 48px; source: root.one; }
        if root.show-b: Image { x: 80px; y: 130px; width: 64px; height: 48px; source: root.one; }
        if root.show-sharp: Image { x: 152px; y: 130px; width: 64px; height: 48px; source: root.one; image-rendering: pixelated; }
        if root.show-tint: Image { x: 224px; y: 130px; width: 64px; height: 48px; source: root.one; colorize: #40a0ff; }
    }
}

/// THE ADDRESS ROW'S ALLOCATOR. Whether a freed block's address comes back at once is the allocator's choice (Windows'
/// heap did not give a freed 174 KB block back in 256 tries on 1 December 2026), so this file's allocator makes the
/// worst case certain for ONE size: a freed block of the address row's picture (a pixel buffer of [`REUSED`] pixels, a
/// size nothing else here has) is not handed back to the system but given, as it is, to the next request of exactly
/// that size and alignment. Every other request goes to the system's allocator unchanged.
struct Recycler;
/// The address row's picture: 257 x 173, so its buffer is 177 844 bytes of pixels after a small header.
const REUSED: (u32, u32) = (257, 173);
const REUSED_BYTES: usize = 257 * 173 * 4;
static FREED: [std::sync::atomic::AtomicUsize; 16] = [const { std::sync::atomic::AtomicUsize::new(0) }; 16];
/// The freed blocks' own layout (size, alignment), learnt from the first one freed.
static FREED_LAYOUT: [std::sync::atomic::AtomicUsize; 2] = [const { std::sync::atomic::AtomicUsize::new(0) }; 2];

fn recycled(layout: std::alloc::Layout) -> bool {
    layout.size() > REUSED_BYTES && layout.size() <= REUSED_BYTES + 64
}

// SAFETY: every block comes from the system's allocator with the layout it is asked for, and a block kept back at
// `dealloc` is handed out again only for the very same layout (size and alignment), to one caller (the slot is
// emptied by an atomic swap).
unsafe impl std::alloc::GlobalAlloc for Recycler {
    unsafe fn alloc(&self, layout: std::alloc::Layout) -> *mut u8 {
        use std::sync::atomic::Ordering::SeqCst;
        if recycled(layout) && FREED_LAYOUT[0].load(SeqCst) == layout.size() && FREED_LAYOUT[1].load(SeqCst) == layout.align() {
            // the block freed last comes back first
            for slot in FREED.iter().rev() {
                let p = slot.swap(0, SeqCst);
                if p != 0 {
                    return p as *mut u8;
                }
            }
        }
        // SAFETY: the caller's contract is `System.alloc`'s.
        unsafe { std::alloc::System.alloc(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: std::alloc::Layout) {
        use std::sync::atomic::Ordering::SeqCst;
        if recycled(layout) {
            let _ = FREED_LAYOUT[0].compare_exchange(0, layout.size(), SeqCst, SeqCst);
            let _ = FREED_LAYOUT[1].compare_exchange(0, layout.align(), SeqCst, SeqCst);
            if FREED_LAYOUT[0].load(SeqCst) == layout.size() && FREED_LAYOUT[1].load(SeqCst) == layout.align() {
                for slot in &FREED {
                    if slot.compare_exchange(0, ptr as usize, SeqCst, SeqCst).is_ok() {
                        return;
                    }
                }
            }
        }
        // SAFETY: the caller's contract is `System.dealloc`'s.
        unsafe { std::alloc::System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Recycler = Recycler;

const LOGICAL: (u32, u32) = (384, 190);
/// A tile's picture: 64 x 48, so one is 12 288 bytes on the card.
const TILE: (u32, u32) = (64, 48);
const TILE_BYTES: u64 = 64 * 48 * 4;
/// The one picture of the four elements: 96 x 72.
const ONE_BYTES: u64 = 96 * 72 * 4;

/// A generated picture of `w` x `h`: a gradient that differs by `seed`, so that a wrong picture, a flipped one and a
/// shifted one all show.
fn picture(w: u32, h: u32, seed: u32) -> SharedPixelBuffer<Rgba8Pixel> {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    for (i, px) in buf.make_mut_slice().iter_mut().enumerate() {
        let (x, y) = (i as u32 % w, i as u32 / w);
        *px = Rgba8Pixel { r: ((x * 255 / w) ^ (seed * 37)) as u8, g: ((y * 255 / h) ^ (seed * 91)) as u8, b: (seed * 53 + x + y) as u8, a: 255 };
    }
    buf
}

/// One colour all over.
fn flat(w: u32, h: u32, rgb: [u8; 3]) -> SharedPixelBuffer<Rgba8Pixel> {
    let mut buf = SharedPixelBuffer::<Rgba8Pixel>::new(w, h);
    buf.make_mut_slice().fill(Rgba8Pixel { r: rgb[0], g: rgb[1], b: rgb[2], a: 255 });
    buf
}

fn address(buf: &SharedPixelBuffer<Rgba8Pixel>) -> usize {
    buf.as_slice().as_ptr() as usize
}

/// The backends this machine has, each with a device. Metal is in the list for the Mac, whose only graphics API it
/// is: without it every row here fails there with "no graphics adapter" (as `backdrop.rs` lists it).
fn backends() -> Vec<(wgpu::Backends, Gpu)> {
    let mut out = Vec::new();
    for backend in [wgpu::Backends::VULKAN, wgpu::Backends::DX12, wgpu::Backends::METAL] {
        match gpu_for(backend) {
            Some(gpu) => out.push((backend, gpu)),
            None => eprintln!("{backend:?}: no adapter; skipped"),
        }
    }
    out
}

/// One frame of `w` this way (`shared`) or upstream's; its picture, and the textures made for run-time pictures in it.
fn frame(gpu: &Gpu, w: &Inst<Pictures>, shared: bool) -> (Vec<u8>, u64) {
    set_shared_pictures(shared);
    let before = pictures_created();
    let px = w.frame(gpu);
    set_shared_pictures(true);
    (px, pictures_created() - before)
}

/// THE ROWS OF THE SHARED TEXTURE, in what the person does: a second view of the same photo, a tile that comes back,
/// a list that is rebuilt with the same pictures and a strip that steps by one each upload nothing the card holds; and
/// every frame is upstream's frame.
/// FALSIFIERS (each run and seen red): `PictureCache::texture` answering as with the sharing off (`if true` for its
/// `if !ON...` test) fails "a second element showing the same buffer: 1 uploads (0 expected)" and the steps after it;
/// `end_frame` letting every released texture go (`self.trim(0)`) fails "the element made again: 1 uploads"; the key
/// without `rendering` (`rendering: Default::default()` in the key) fails "sampled by the nearest pixel: frame differs
/// from upstream's".
#[test]
fn a_picture_on_the_card_is_shared_and_an_element_made_again_uploads_nothing() {
    if !hw_child::run_here(module_path!(), "a_picture_on_the_card_is_shared_and_an_element_made_again_uploads_nothing") {
        return;
    }
    let clock = platform();
    let mut fails: Vec<String> = Vec::new();
    let gpus = backends();
    assert!(!gpus.is_empty(), "no graphics adapter: the row ran nothing");
    for (backend, gpu) in &gpus {
        for scale in [1.0f32, 1.5] {
            // What earlier windows of this process left (the rows' windows are never torn down).
            let alive0 = pictures_live_bytes();
            let a = inst(gpu, LOGICAL, scale, || Pictures::new().expect("component")); // this way
            let b = inst(gpu, LOGICAL, scale, || Pictures::new().expect("component")); // upstream's way
            let photos: Vec<Image> = (0..25).map(|i| Image::from_rgba8(picture(TILE.0, TILE.1, i))).collect();
            let one = Image::from_rgba8(picture(96, 72, 99));
            let (model_a, model_b) = (Rc::new(VecModel::from(photos[..24].to_vec())), Rc::new(VecModel::from(photos[..24].to_vec())));
            a.ui.set_pics(ModelRc::from(model_a.clone()));
            b.ui.set_pics(ModelRc::from(model_b.clone()));
            let step = |name: &str, expect: u64, upstream_at_least: u64, fails: &mut Vec<String>| {
                clock.set(clock.get() + 16);
                let shared0 = pictures_shared();
                let (pa, na) = frame(gpu, &a, true);
                let hits = pictures_shared() - shared0;
                let (pb, nb) = frame(gpu, &b, false);
                if pa != pb {
                    let n = pa.chunks(4).zip(pb.chunks(4)).filter(|(x, y)| x != y).count();
                    fails.push(format!("{backend:?} {scale}x, {name}: frame differs from upstream's in {n} pixels"));
                }
                if na != expect {
                    fails.push(format!("{backend:?} {scale}x, {name}: {na} uploads ({expect} expected)"));
                }
                if nb < upstream_at_least {
                    fails.push(format!("{backend:?} {scale}x, {name}: upstream's way made {nb} uploads (at least {upstream_at_least}): the step did not ask for the pictures again"));
                }
                eprintln!("{backend:?} {scale}x, {name}: uploads {na} (upstream's way {nb}), taken from the card {hits}");
            };
            for w in [&a, &b] {
                w.ui.set_one(one.clone());
                w.ui.set_show_a(true);
            }
            step("24 tiles and one picture, first shown", 25, 25, &mut fails);
            for w in [&a, &b] {
                w.ui.set_show_b(true);
            }
            step("a second element showing the same buffer", 0, 1, &mut fails);
            for w in [&a, &b] {
                w.ui.set_show_a(false);
                w.ui.set_show_b(false);
            }
            step("both elements gone", 0, 0, &mut fails);
            for w in [&a, &b] {
                w.ui.set_show_a(true);
            }
            step("the element made again", 0, 1, &mut fails);
            // the list made again with the same pictures (a rebuilt model: every tile's element is a new one)
            a.ui.set_pics(ModelRc::from(Rc::new(VecModel::from(photos[..24].to_vec()))));
            b.ui.set_pics(ModelRc::from(Rc::new(VecModel::from(photos[..24].to_vec()))));
            step("the list made again with the same pictures", 0, 24, &mut fails);
            // a strip's step: every tile takes its neighbour's picture, and one new picture enters at the end
            a.ui.set_pics(ModelRc::from(model_a.clone()));
            b.ui.set_pics(ModelRc::from(model_b.clone()));
            step("the first list back", 0, 24, &mut fails);
            for model in [&model_a, &model_b] {
                for i in 0..model.row_count() {
                    model.set_row_data(i, photos[i + 1].clone());
                }
            }
            step("the strip stepped by one", 1, 24, &mut fails);
            for w in [&a, &b] {
                w.ui.set_show_sharp(true);
            }
            step("the same buffer sampled by the nearest pixel", 1, 1, &mut fails);
            for w in [&a, &b] {
                w.ui.set_show_tint(true);
            }
            step("the same buffer tinted", 0, 1, &mut fails);
            // One texture each for the 24 tiles shown, the picture and its nearest-pixel twin, and the tile that left the
            // strip (kept); upstream's way has one for each element (24 tiles and the three elements that show the one picture).
            let alive = pictures_live_bytes() - alive0;
            let expect = 25 * TILE_BYTES + 2 * ONE_BYTES + 24 * TILE_BYTES + 3 * ONE_BYTES;
            if alive != expect {
                fails.push(format!("{backend:?} {scale}x: {alive} bytes of pictures alive at the end ({expect} expected)"));
            }
        }
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// The centre pixel of the picture `show-a` draws.
fn shown(px: &[u8], scale: f32) -> [u8; 3] {
    let (w, x, y) = ((LOGICAL.0 as f32 * scale).round() as usize, (40.0 * scale) as usize, (154.0 * scale) as usize);
    let at = (y * w + x) * 4;
    [px[at], px[at + 1], px[at + 2]]
}

/// THE ROW THAT MATTERS MOST: the texture is found by the ADDRESS of the picture's pixels, and an address is given to
/// another buffer once its buffer is freed. So the cache's entry holds the buffer for as long as it lives (the address
/// cannot be reused while it could be found), and once the entry has gone a new buffer at the same address is a new
/// picture. Both halves, on real addresses, with this file's allocator giving a freed picture's block to the very next
/// picture of its size ([`Recycler`]): (1) the red picture is no longer shown and is kept (the application still holds
/// it); then the application lets go of it and no frame is drawn, so the kept entry holds the last handle: 16 new
/// buffers of its size are made, none may get its address, and the green one that is shown must be drawn green; (2)
/// once a frame has ended with nobody but the cache holding a picture, its entry is gone and its buffer freed, and the
/// next buffer DOES get a freed picture's address (the row fails if it does not: it would have proved nothing): that
/// blue one must be drawn blue.
/// FALSIFIER (run and seen red): the entry not holding the buffer (`buffer: SharedImageBuffer::RGBA8(SharedPixelBuffer::new(1, 1))`
/// in `PictureCache::texture`; with it `note_released` not asking who holds the buffer, or the entry would go at once
/// for its stand-in buffer) fails "while the red picture's entry was kept its address was given to a new buffer" and
/// "the red picture shows where the green one was set".
#[test]
fn a_buffer_freed_and_a_new_one_at_its_address_never_shows_the_old_picture() {
    if !hw_child::run_here(module_path!(), "a_buffer_freed_and_a_new_one_at_its_address_never_shows_the_old_picture") {
        return;
    }
    let clock = platform();
    let mut fails: Vec<String> = Vec::new();
    let gpus = backends();
    assert!(!gpus.is_empty(), "no graphics adapter: the row ran nothing");
    let (red, green, blue) = ([220, 30, 30], [30, 200, 60], [40, 60, 230]);
    let (pw, ph) = REUSED;
    for (backend, gpu) in &gpus {
        let scale = 1.0;
        let w = inst(gpu, LOGICAL, scale, || Pictures::new().expect("component"));
        let next = |w: &Inst<Pictures>| {
            clock.set(clock.get() + 16);
            frame(gpu, w, true)
        };
        let kept0 = pictures_kept_bytes();
        let alive0 = pictures_live_bytes();
        let red_buf = flat(pw, ph, red);
        let red_at = address(&red_buf);
        let red_held = Image::from_rgba8(red_buf);
        w.ui.set_one(red_held.clone());
        w.ui.set_show_a(true);
        let (px, made) = next(&w);
        if shown(&px, scale) != red || made != 1 {
            fails.push(format!("{backend:?}: the red picture: drawn {:?} with {made} uploads", shown(&px, scale)));
        }
        // (1) No element shows the red picture; the application still holds it, so its texture is kept.
        w.ui.set_show_a(false);
        w.ui.set_one(Image::default());
        let _ = next(&w);
        if pictures_kept_bytes() - kept0 != u64::from(pw * ph * 4) {
            fails.push(format!("{backend:?}: with the red picture's element gone {} bytes are kept ({} expected)", pictures_kept_bytes() - kept0, pw * ph * 4));
        }
        // The application lets go of it, and no frame is drawn: the kept entry has the last handle to its buffer.
        drop(red_held);
        let mut tries: Vec<SharedPixelBuffer<Rgba8Pixel>> = Vec::new();
        for _ in 0..16 {
            let buf = flat(pw, ph, green);
            let hit = address(&buf) == red_at;
            tries.push(buf);
            if hit {
                fails.push(format!("{backend:?}: while the red picture's entry was kept its address was given to a new buffer"));
                break;
            }
        }
        // The other new buffers stay to the end, so the only freed blocks of this size below are the two pictures'.
        let green_buf = tries.pop().expect("a green buffer");
        let green_at = address(&green_buf);
        w.ui.set_one(Image::from_rgba8(green_buf));
        w.ui.set_show_a(true);
        let (px, made) = next(&w);
        if shown(&px, scale) == red {
            fails.push(format!("{backend:?}: the red picture shows where the green one was set"));
        } else if shown(&px, scale) != green || made != 1 {
            fails.push(format!("{backend:?}: the green picture: drawn {:?} with {made} uploads", shown(&px, scale)));
        }
        // The frame that drew the green picture ended with nobody but the cache holding the red one: it is not kept.
        if pictures_kept_bytes() != kept0 {
            fails.push(format!("{backend:?}: the red picture nobody holds any more: {} bytes kept", pictures_kept_bytes() - kept0));
        }
        // (2) The green picture goes the same way: no element, no holder, and after the next frame no entry.
        w.ui.set_show_a(false);
        w.ui.set_one(Image::default());
        let _ = next(&w);
        if pictures_live_bytes() != alive0 {
            fails.push(format!("{backend:?}: with no element and no holder {} bytes of pictures are alive", pictures_live_bytes() - alive0));
        }
        let blue_buf = flat(pw, ph, blue);
        match (address(&blue_buf) == red_at || address(&blue_buf) == green_at).then_some(blue_buf) {
            None => fails.push(format!("{backend:?}: the new buffer did not get a freed picture's address: the row proved nothing")),
            Some(blue_buf) => {
                let which = if address(&blue_buf) == red_at { "red" } else { "green" };
                w.ui.set_one(Image::from_rgba8(blue_buf));
                w.ui.set_show_a(true);
                let (px, made) = next(&w);
                eprintln!("{backend:?}: a new buffer got the freed {which} picture's address; drawn {:?} with {made} uploads", shown(&px, scale));
                if shown(&px, scale) != blue || made != 1 {
                    fails.push(format!("{backend:?}: a new buffer at the freed {which} picture's address: drawn {:?} with {made} uploads (blue {blue:?} with 1 expected)", shown(&px, scale)));
                }
            }
        }
        // The blue picture goes too, so the next backend starts with nothing of this one's.
        w.ui.set_show_a(false);
        w.ui.set_one(Image::default());
        let _ = next(&w);
        drop((w, tries));
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// What is kept for pictures no element shows stays within the budget, the pictures let go longest ago go first, a
/// kept picture shown again uploads nothing, a picture larger than an eighth of the budget is not kept, and
/// `release_kept_graphics` (the app's memory releases) lets go of all that is kept and of nothing an element shows.
/// FALSIFIERS (each run and seen red): `trim` doing nothing fails "kept N bytes: over the budget"; `trim` taking the
/// newest first (`pop_back`) fails "the tiles let go last: N uploads"; `note_released` keeping a large picture like any
/// other fails "a large picture let go"; `release_kept` trimming to the budget instead of 0 fails "after the release N
/// bytes are still kept".
#[test]
fn the_keep_stays_within_its_budget_and_lets_the_oldest_go_first() {
    if !hw_child::run_here(module_path!(), "the_keep_stays_within_its_budget_and_lets_the_oldest_go_first") {
        return;
    }
    let clock = platform();
    let mut fails: Vec<String> = Vec::new();
    let gpus = backends();
    assert!(!gpus.is_empty(), "no graphics adapter: the row ran nothing");
    let budget = 10 * TILE_BYTES;
    set_picture_keep_bytes(Some(budget));
    for (backend, gpu) in &gpus {
        // What the earlier backend's window left (the rows' windows are never torn down); nothing of it is kept.
        let alive0 = pictures_live_bytes();
        let live = || pictures_live_bytes() - alive0;
        let w = inst(gpu, LOGICAL, 1.0, || Pictures::new().expect("component"));
        let photos: Vec<Image> = (0..24).map(|i| Image::from_rgba8(picture(TILE.0, TILE.1, i))).collect();
        let show = |range: std::ops::Range<usize>| {
            clock.set(clock.get() + 16);
            w.ui.set_pics(ModelRc::from(Rc::new(VecModel::from(photos[range].to_vec()))));
            frame(gpu, &w, true).1
        };
        let made = show(0..24);
        if made != 24 || pictures_kept_bytes() != 0 || live() != 24 * TILE_BYTES {
            fails.push(format!("{backend:?}: 24 tiles shown: {made} uploads, {} bytes kept, {} alive", pictures_kept_bytes(), live()));
        }
        // The first twelve go, then the last twelve: 24 let go, 10 may stay, and they are of the last twelve.
        let _ = show(12..24);
        if pictures_kept_bytes() != budget {
            fails.push(format!("{backend:?}: twelve tiles let go: kept {} bytes ({budget} expected: the budget)", pictures_kept_bytes()));
        }
        let _ = show(0..0);
        let (kept, alive) = (pictures_kept_bytes(), live());
        if kept > budget {
            fails.push(format!("{backend:?}: kept {kept} bytes: over the budget of {budget}"));
        }
        if kept != budget || alive != budget {
            fails.push(format!("{backend:?}: every tile let go: {kept} bytes kept and {alive} alive ({budget} expected for both)"));
        }
        // A picture larger than an eighth of the budget goes with its element and pushes nothing out of the keep
        // (the application still holds it, so it is its size that keeps it out).
        let large = Image::from_rgba8(picture(96, 72, 99));
        w.ui.set_one(large.clone());
        w.ui.set_show_a(true);
        clock.set(clock.get() + 16);
        let _ = frame(gpu, &w, true);
        w.ui.set_show_a(false);
        w.ui.set_one(Image::default());
        clock.set(clock.get() + 16);
        let _ = frame(gpu, &w, true);
        let (kept, alive) = (pictures_kept_bytes(), live());
        if kept != budget || alive != budget {
            fails.push(format!("{backend:?}: a large picture let go: {kept} bytes kept and {alive} alive ({budget} expected for both: it is not kept)"));
        }
        let made = show(12..24);
        if made != 2 {
            fails.push(format!("{backend:?}: the tiles let go last: {made} uploads (2 expected: ten of the twelve were kept)"));
        }
        let made = show(0..12);
        if made != 12 {
            fails.push(format!("{backend:?}: the tiles let go first: {made} uploads (12 expected: none of them was kept)"));
        }
        // The app's memory release: what is kept goes, what is shown stays.
        release_kept_graphics();
        let (kept, alive) = (pictures_kept_bytes(), live());
        if kept != 0 {
            fails.push(format!("{backend:?}: after the release {kept} bytes are still kept"));
        }
        if alive != 12 * TILE_BYTES {
            fails.push(format!("{backend:?}: after the release {alive} bytes are alive ({} expected: the twelve tiles shown)", 12 * TILE_BYTES));
        }
        let made = show(0..12);
        if made != 0 {
            fails.push(format!("{backend:?}: the tiles shown through the release: {made} uploads when their list is made again"));
        }
        drop((w, large));
    }
    set_picture_keep_bytes(None);
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// A PICTURE NOBODY ELSE HOLDS IS NOT KEPT, in what the person does: an animated picture plays (each frame is a
/// picture the player holds, shown one after another) and loops, then the person leaves it for a still photo and the
/// player is gone; and a tile's picture that the application's own store still holds, then drops.
/// - while it plays, a frame shown again on the next loop uploads nothing (the player holds it, so it is kept);
/// - after leaving, the frame that drew the still photo ends with none of the animation's bytes kept or alive;
/// - a picture let go by its element and still held by the application is kept, and shown again uploads nothing;
/// - once the application drops it, the next frame ends with it gone from the keep.
///
/// FALSIFIERS (each run and seen red): `note_released` never asking who holds the buffer (`owners(..) == Some(1)`
/// replaced by `false`) fails "after leaving the animation N bytes of its frames are kept"; asking only for the
/// textures just let go (`e.kept.is_none() && owners(..) == Some(1)`) fails "dropped by the application while kept: N
/// bytes still kept"; `owners` answering 1 for every buffer fails "the second loop: N uploads" and "still held by the
/// application: N bytes kept".
#[test]
fn a_picture_nobody_else_holds_is_not_kept() {
    if !hw_child::run_here(module_path!(), "a_picture_nobody_else_holds_is_not_kept") {
        return;
    }
    let clock = platform();
    let mut fails: Vec<String> = Vec::new();
    let gpus = backends();
    assert!(!gpus.is_empty(), "no graphics adapter: the row ran nothing");
    for (backend, gpu) in &gpus {
        let (kept0, alive0) = (pictures_kept_bytes(), pictures_live_bytes());
        let kept = || pictures_kept_bytes() - kept0;
        let alive = || pictures_live_bytes() - alive0;
        let w = inst(gpu, LOGICAL, 1.0, || Pictures::new().expect("component"));
        let next = |w: &Inst<Pictures>| {
            clock.set(clock.get() + 16);
            frame(gpu, w, true).1
        };
        w.ui.set_show_a(true);
        // The animation: six frames of 96 x 72 that the player holds, shown one after another, twice round.
        let player: Vec<Image> = (0..6).map(|i| Image::from_rgba8(picture(96, 72, 200 + i))).collect();
        let mut loops = [0u64; 2];
        for made in &mut loops {
            for f in &player {
                w.ui.set_one(f.clone());
                *made += next(&w);
            }
        }
        if loops != [6, 0] {
            fails.push(format!("{backend:?}: the first loop: {} uploads (6 expected); the second loop: {} uploads (0 expected: the player holds its frames)", loops[0], loops[1]));
        }
        if kept() != 5 * ONE_BYTES || alive() != 6 * ONE_BYTES {
            fails.push(format!("{backend:?}: while the animation plays {} bytes are kept and {} alive ({} and {} expected: its other five frames)", kept(), alive(), 5 * ONE_BYTES, 6 * ONE_BYTES));
        }
        // The person leaves for a still photo; the player and its frames are gone.
        let still = Image::from_rgba8(picture(TILE.0, TILE.1, 3));
        w.ui.set_one(still.clone());
        drop(player);
        let made = next(&w);
        eprintln!("{backend:?}: after leaving an animation of six frames ({} bytes): {} bytes kept, {} alive (the still photo is {TILE_BYTES})", 6 * ONE_BYTES, kept(), alive());
        if made != 1 || kept() != 0 {
            fails.push(format!("{backend:?}: after leaving the animation {} bytes of its frames are kept (0 expected), {made} uploads", kept()));
        }
        if alive() != TILE_BYTES {
            fails.push(format!("{backend:?}: after leaving the animation {} bytes of pictures are alive ({TILE_BYTES} expected: the still photo)", alive()));
        }
        // A picture the application still holds is kept when its element lets go, and comes back without an upload.
        w.ui.set_one(Image::default());
        let _ = next(&w);
        if kept() != TILE_BYTES {
            fails.push(format!("{backend:?}: let go by its element, still held by the application: {} bytes kept ({TILE_BYTES} expected)", kept()));
        }
        w.ui.set_one(still.clone());
        let made = next(&w);
        if made != 0 {
            fails.push(format!("{backend:?}: the kept picture shown again: {made} uploads (0 expected)"));
        }
        w.ui.set_one(Image::default());
        let _ = next(&w);
        let _ = next(&w);
        if kept() != TILE_BYTES {
            fails.push(format!("{backend:?}: still held by the application, two frames on: {} bytes kept ({TILE_BYTES} expected)", kept()));
        }
        // The application drops it while it is kept: the next frame ends without it.
        drop(still);
        let _ = next(&w);
        if kept() != 0 || alive() != 0 {
            fails.push(format!("{backend:?}: dropped by the application while kept: {} bytes still kept, {} alive (0 expected)", kept(), alive()));
        }
        drop(w);
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}

/// A RELEASE WHILE A FRAME IS BEING DRAWN waits for that frame's flush. Between a frame's item walk and its flush the
/// frame's commands are queued, and a command may name a texture that only the keep holds (a picture drawn directly:
/// its cache entry is the texture's one holder as soon as the draw returns). `release_kept_graphics` called there (a
/// rendering callback) must not delete it: the frame is the frame drawn with no release, and once it is flushed the
/// release is done (nothing is kept).
/// FALSIFIERS (each run and seen red): `release_kept_graphics` releasing at once while a frame is drawn (its
/// `DRAWING` test taken out) fails "the frame with a release in it differs" or stops the row in the renderer; a frame's
/// end not doing the asked release (`Drawing::flushed` without its `release_now`) fails "after the frame N bytes are
/// still kept".
#[test]
fn a_release_while_a_frame_is_drawn_waits_for_its_flush() {
    if !hw_child::run_here(module_path!(), "a_release_while_a_frame_is_drawn_waits_for_its_flush") {
        return;
    }
    let clock = platform();
    let mut fails: Vec<String> = Vec::new();
    let gpus = backends();
    assert!(!gpus.is_empty(), "no graphics adapter: the row ran nothing");
    for (backend, gpu) in &gpus {
        let kept0 = pictures_kept_bytes();
        let a = inst(gpu, LOGICAL, 1.0, || Pictures::new().expect("component")); // a release in its frame
        let b = inst(gpu, LOGICAL, 1.0, || Pictures::new().expect("component")); // none
        let photos: Vec<Image> = (0..8).map(|i| Image::from_rgba8(picture(TILE.0, TILE.1, i))).collect();
        let direct = Image::from_rgba8(picture(96, 72, 77));
        // Eight tiles shown and let go in both windows: something is kept before the frame in question.
        for w in [&a, &b] {
            w.ui.set_pics(ModelRc::from(Rc::new(VecModel::from(photos.clone()))));
            clock.set(clock.get() + 16);
            let plain = w.frame(gpu);
            w.ui.set_pics(ModelRc::from(Rc::new(VecModel::from(Vec::<Image>::new()))));
            clock.set(clock.get() + 16);
            let empty = w.frame(gpu);
            if plain == empty {
                fails.push(format!("{backend:?}: the tiles drew nothing: the row proved nothing"));
            }
        }
        if pictures_kept_bytes() - kept0 != 16 * TILE_BYTES {
            fails.push(format!("{backend:?}: before the frame {} bytes are kept ({} expected)", pictures_kept_bytes() - kept0, 16 * TILE_BYTES));
        }
        clock.set(clock.get() + 16);
        let without = b.frame_with(gpu, &|draw| draw(direct.clone()));
        let asked = std::cell::Cell::new(false);
        let with = a.frame_with(gpu, &|draw| {
            draw(direct.clone());
            release_kept_graphics();
            asked.set(true);
        });
        if !asked.get() {
            fails.push(format!("{backend:?}: the frame never called in: the row proved nothing"));
        }
        if with != without {
            let n = with.chunks(4).zip(without.chunks(4)).filter(|(x, y)| x != y).count();
            fails.push(format!("{backend:?}: the frame with a release in it differs from the frame without in {n} pixels"));
        }
        let plain = b.frame(gpu);
        if plain == without {
            fails.push(format!("{backend:?}: the picture drawn directly drew nothing: the row proved nothing"));
        }
        // The release was done after the frame's flush: nothing is kept, in either window.
        let kept = pictures_kept_bytes() - kept0;
        eprintln!("{backend:?}: a release asked for inside a frame: the frame is the same; {kept} bytes kept after it");
        if kept != 0 {
            fails.push(format!("{backend:?}: after the frame {kept} bytes are still kept (0 expected: the release is done after the flush)"));
        }
        drop((a, b));
    }
    assert!(fails.is_empty(), "{}", fails.join("\n"));
}
