//! v0.8.145 (E2) — **the CPU half of the new path's byte-pin discipline.**
//!
//! The JPEG byte-pin machinery is untouched by this round; this is a parallel set with its own
//! digests, its own inputs and its own falsifiers, because the hardware HEIC path is a different
//! pipeline that happens to end in the same packed-RGB8 contract.
//!
//! Every row of `falcon_decode::yuv_kernel::GOLDEN_PINS` is run through the CPU reference and its
//! SHA-256 asserted. The GPU twin (`falcon-gpu/tests/yuv_kernel_twin.rs`) iterates the SAME table
//! and asserts byte-equality with this side — so "the twins agree" and "the CPU reference is
//! right" are two independent failures.
//!
//! The digests are real SHA-256 over the packed RGB8 buffer, so any of them can be re-derived with
//! `sha256sum` on a dumped file (`cargo run -p falcon-decode --example yuv_kernel_probe -- --dump`)
//! with no Falcon code in the loop.

use falcon_decode::yuv_kernel::*;

/// Load the optional private tiles at runtime; public synthetic coverage needs no photo files.
#[path = "../../test-support/private_tiles.rs"]
mod private_tiles;
fn fixtures() -> private_tiles::PrivateTiles { private_tiles::load() }

/// **The pin.** Every golden row, printed whole before it is judged, then asserted.
///
/// FALSIFIER (run and restored during the v0.8.145 round): flip `ROUND_ADDEND` from `1 << 19` to 0
/// in `yuv_kernel.rs` and every one of these rows reddens with a different digest — which is what
/// says the pins are over the real arithmetic and not over a constant.
#[test]
fn the_golden_digests_hold_on_the_cpu_reference() {
    let tiles = fixtures();
    let fx = tiles.refs();
    let mut bad = Vec::new();
    println!("{:<40} {:>10} {:>4}x{:<4} sha256", "case", "bytes", "w", "h");
    for c in tiles.cases() {
        let rgb = yuv_golden_cpu_rgb(c, &fx);
        assert_eq!(rgb.len(), (c.w * c.h * 3) as usize, "{}: output must be packed RGB8 w*3", c.name);
        let d = sha256_hex(&rgb);
        println!("{:<40} {:>10} {:>4}x{:<4} {d}", c.name, rgb.len(), c.w, c.h);
        if d != c.digest {
            bad.push(format!("  {:<40} pinned {} got {d}", c.name, c.digest));
        }
    }
    assert!(bad.is_empty(), "golden digest drift on {} row(s):\n{}", bad.len(), bad.join("\n"));
}

/// The kernel must not panic on ANY byte pattern. 4 000 randomly-filled NV12 frames across the odd
/// and even dimension classes and the whole parameter space — the same fail-closed discipline E1's
/// `heif_grid_fuzz_survives_byte_flips` applies to the container.
#[test]
fn kernel_fuzz_never_panics_and_always_fills_the_output() {
    let mut seed = 0x243F6A8885A308D3u64;
    let mut rnd = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed.wrapping_mul(0x2545F4914F6CDD1D)
    };
    let dims = [(1u32, 1u32), (1, 7), (7, 1), (3, 5), (8, 8), (9, 9), (16, 3), (33, 17)];
    let mats = [YuvMatrix::Bt601, YuvMatrix::Bt709];
    let rngs = [YuvRange::Full, YuvRange::Limited];
    let sits = [ChromaSiting::Left, ChromaSiting::Center];
    let mut n = 0usize;
    for i in 0..4000u32 {
        let (w, h) = dims[(i as usize) % dims.len()];
        let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
        let y: Vec<u8> = (0..w * h).map(|_| (rnd() >> 24) as u8).collect();
        let uv: Vec<u8> = (0..2 * cw * ch).map(|_| (rnd() >> 24) as u8).collect();
        let p = YuvParams {
            matrix: mats[(rnd() % 2) as usize],
            range: rngs[(rnd() % 2) as usize],
            siting: sits[(rnd() % 2) as usize],
        };
        let rgb = nv12_to_rgb8(&Nv12Frame::packed(&y, &uv, w, h), p).expect("a well-formed frame converts");
        assert_eq!(rgb.len(), (w * h * 3) as usize);
        n += 1;
    }
    assert_eq!(n, 4000, "the fuzz loop must actually have run");
}
