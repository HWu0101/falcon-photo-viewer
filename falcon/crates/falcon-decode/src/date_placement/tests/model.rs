// The made-up library: names, true capture dates (camera wall clock, naive seconds) and modified
// times (local wall clock, naive seconds). The study used Sydney; its spring-forward gap is
// pinned here so these generated inputs do not depend on the test machine's time zone.
use super::common::*;

#[derive(Clone, Debug)]
pub struct MPhoto {
    pub name: String,    // file name with extension
    pub kind: i32,       // >= 0: camera EXIF block index; -1: JPEG with no EXIF; -2: PNG
    pub e: Option<i64>,  // capture date (naive) or none
    pub m: i64,          // modified time, local naive seconds
    pub tag: u8,         // 0 plain, 1 edited in place, 2 export (for the read breakdown only)
}

#[derive(Clone, Debug)]
pub struct MFolder {
    pub name: String,
    pub photos: Vec<MPhoto>, // natural name order
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Size {
    Lib(usize, usize), // photos, folders
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[expect(dead_code, reason = "the study's scenario set: the generator builds every scenario; the rows ask only for Clean and Typical")]
pub enum Scen {
    Clean,
    Edited(f64),     // share of photos edited in place
    Exports(f64),    // share of photos that get an export beside them
    CopyTime(f64),   // share of folders whose modified times are a copy's
    Merged(f64),     // share of folders holding two cameras
    Wrap(f64),       // share of folders whose counter wraps 9999 -> 0001
    ClockChange(f64),// share of folders with a clock / zone change midway
    Fat2s(f64),      // share of folders with 2 s file stamps
    Mix,             // a made-up messy mix of all of the above
    Typical,         // the main session's reading of the owner's description (14 Nov)
    TypicalHeavier,  // the same shape with more of everything
}

/// Camera kinds of the library: name prefix and how long one photo takes to write.
pub struct Cam {
    pub prefix: &'static str,
    pub block: i32,
    pub write_s: (f64, f64),
}

pub fn cams(n_blocks: usize) -> Vec<Cam> {
    let b = |i: usize| (i % n_blocks.max(1)) as i32;
    vec![
        Cam { prefix: "IMG_", block: b(0), write_s: (0.12, 0.2) },
        Cam { prefix: "DSCF", block: b(1), write_s: (0.15, 0.35) },
        Cam { prefix: "DSC_", block: b(2), write_s: (0.1, 0.25) },
    ]
}

/// One shoot's capture times (f64 seconds, naive wall clock), sorted.
pub fn shoot_times(rng: &mut Rng, start: f64, n: usize, span_days: f64) -> Vec<f64> {
    let sessions = ((n as f64 / 120.0).round() as usize).clamp(1, 12).max(((span_days * 2.0) as usize).min(n / 20).max(1));
    let span = span_days * 86400.0;
    let mut starts: Vec<f64> = (0..sessions).map(|_| start + rng.range(0.0, span)).collect();
    starts.sort_by(|a, b| a.partial_cmp(b).unwrap());
    // sizes per session
    let mut w: Vec<f64> = (0..sessions).map(|_| rng.range(0.3, 1.7)).collect();
    let sw: f64 = w.iter().sum();
    w.iter_mut().for_each(|x| *x /= sw);
    let mut counts: Vec<usize> = w.iter().map(|x| (x * n as f64).floor() as usize).collect();
    let mut left = n - counts.iter().sum::<usize>();
    let mut i = 0;
    while left > 0 {
        counts[i % sessions] += 1;
        left -= 1;
        i += 1;
    }
    let mut out = Vec::with_capacity(n);
    let mut last_end = f64::MIN;
    for (s, c) in starts.iter().zip(counts) {
        let mut t = s.max(last_end + 60.0);
        let mut burst_left = 0usize;
        let mut burst_gap = 0.1;
        for _ in 0..c {
            out.push(t);
            if burst_left == 0 && rng.chance(0.02) {
                // a high-speed burst like the real run of 56 (11 frames a second)
                burst_left = rng.int(10, 60) as usize;
                burst_gap = rng.range(0.08, 0.2);
            }
            if burst_left > 0 {
                burst_left -= 1;
                t += burst_gap * rng.range(0.9, 1.1);
                continue;
            }
            let r = rng.f();
            let gap = if r < 0.50 {
                rng.range(0.12, 1.0) // burst
            } else if r < 0.95 {
                rng.range(2.0, 90.0)
            } else {
                rng.range(180.0, 1500.0)
            };
            t += gap;
        }
        last_end = t;
    }
    out
}

/// The per-shoot clock difference (file time minus capture time beyond the write lag).
pub fn clock_diff(rng: &mut Rng) -> i64 {
    let r = rng.f();
    if r < 0.75 {
        0
    } else if r < 0.87 {
        3600 * rng.sign()
    } else if r < 0.95 {
        3600 * rng.int(2, 11) * rng.sign()
    } else if r < 0.98 {
        1800 * rng.sign()
    } else {
        19800
    }
}

/// Write-completion times of a camera writing photos one after another (a queue): a burst piles up.
pub fn write_times(rng: &mut Rng, t: &[f64], w: (f64, f64)) -> Vec<f64> {
    // measured on the real run of 56 (step 1): m - e starts at 1 s and grows to 4 s over a 5 s burst
    // at 11 frames a second, i.e. about 1 s of latency and about 0.14 s of writing per photo
    let wt = rng.range(w.0, w.1);
    let lat = rng.range(0.5, 1.2);
    let mut c = Vec::with_capacity(t.len());
    let mut prev = f64::MIN;
    for &ti in t {
        let done = (ti + lat).max(prev) + wt * rng.range(0.8, 1.25);
        c.push(done);
        prev = done;
    }
    c
}

struct Raw {
    // a shoot before naming: per photo (camera index, true t, write c, clock skew applied to e and m, extra m shift)
    cam: Vec<usize>,
    t: Vec<f64>,
    c: Vec<f64>,
    e_shift: Vec<i64>,
    m_shift: Vec<i64>,
}

/// The original model's local -> UTC -> local round trip, pinned to the Sydney study zone.
/// For its dates (2018 onward), only 02:00 on October's first Sunday moves forward one hour.
pub fn round_trip(m: i64) -> i64 {
    use chrono::{Datelike, Timelike};
    let date = chrono::DateTime::from_timestamp(m, 0).unwrap();
    let gap = date.month() == 10 && date.day() <= 7
        && date.weekday() == chrono::Weekday::Sun && date.hour() == 2;
    m + if gap { 3600 } else { 0 }
}

pub fn scen_rates(scen: Scen) -> [f64; 7] {
    // edit, export, copy, merge, wrap, clock, fat
    match scen {
        Scen::Clean => [0.0; 7],
        Scen::Edited(r) => [r, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0],
        Scen::Exports(r) => [0.0, r, 0.0, 0.0, 0.0, 0.0, 0.0],
        Scen::CopyTime(r) => [0.0, 0.0, r, 0.0, 0.0, 0.0, 0.0],
        Scen::Merged(r) => [0.0, 0.0, 0.0, r, 0.0, 0.0, 0.0],
        Scen::Wrap(r) => [0.0, 0.0, 0.0, 0.0, r, 0.0, 0.0],
        Scen::ClockChange(r) => [0.0, 0.0, 0.0, 0.0, 0.0, r, 0.0],
        Scen::Fat2s(r) => [0.0, 0.0, 0.0, 0.0, 0.0, 0.0, r],
        Scen::Mix => [0.05, 0.05, 0.10, 0.10, 0.10, 0.10, 0.50],
        Scen::Typical => [0.01, 0.01, 0.05, 0.10, 0.01, 0.02, 0.50],
        Scen::TypicalHeavier => [0.03, 0.03, 0.10, 0.20, 0.02, 0.05, 0.50],
    }
}

/// Build a library. The base (folder sizes, capture times, clocks, names) comes from per-folder
/// random streams that no scenario touches, so every scenario changes only what it breaks.
/// Folder-level scenarios pick folders by a fixed per-folder draw `u < rate`, so the folders hit at
/// 10% are also hit at 50%. For the single folder, a folder-level scenario applies when its rate > 0.
pub fn build(size: Size, scen: Scen, seed: u64, n_blocks: usize) -> Vec<MFolder> {
    let mut rng = Rng(seed);
    let cams = cams(n_blocks);
    let (n_total, n_folders) = match size {
        Size::Lib(n, f) => (n, f),
    };
    let [r_edit, r_exp, r_copy, r_merge, r_wrap, r_clock, r_fat] = scen_rates(scen);
    let one = n_folders == 1;
    // folder sizes; library: 2% of folders are screenshot folders (no capture date)
    let mut kinds: Vec<bool> = vec![false; n_folders];
    let mut sizes: Vec<usize>;
    if one {
        sizes = vec![n_total];
    } else {
        let n_screens = ((n_folders as f64) * 0.02).round().max(1.0) as usize;
        let step = n_folders / n_screens;
        for s in 0..n_screens {
            kinds[s * step + step / 2] = true;
        }
        let mut raw: Vec<f64> = kinds.iter().map(|&s| if s { rng.range(40.0, 400.0) } else { (110f64.ln() + 0.85 * rng.normal()).exp() }).collect();
        for _ in 0..40 {
            let sum: f64 = raw.iter().sum();
            let f = n_total as f64 / sum;
            raw.iter_mut().for_each(|x| *x = (*x * f).clamp(50.0, 2000.0));
        }
        sizes = raw.iter().map(|x| x.round() as usize).collect();
        let mut diff = n_total as i64 - sizes.iter().sum::<usize>() as i64;
        let mut i = 0;
        while diff != 0 {
            let j = i % sizes.len();
            if diff > 0 && sizes[j] < 2000 {
                sizes[j] += 1;
                diff -= 1;
            } else if diff < 0 && sizes[j] > 50 {
                sizes[j] -= 1;
                diff += 1;
            }
            i += 1;
        }
    }
    let t_lib0 = exif_datetime_epoch("2018:01:01 00:00:00").unwrap() as f64;
    let t_lib1 = exif_datetime_epoch("2026:10:31 00:00:00").unwrap() as f64;
    let mut starts: Vec<f64> = (0..n_folders).map(|_| rng.range(t_lib0, t_lib1)).collect();
    starts.sort_by(|a, b| a.partial_cmp(b).unwrap());
    if one {
        starts[0] = exif_datetime_epoch("2026:03:02 08:00:00").unwrap() as f64;
    }
    let hit = |u: f64, r: f64| if one { r > 0.0 } else { u < r };
    let mut out = Vec::with_capacity(n_folders);
    let mut screen_no = 0;
    for fi in 0..n_folders {
        let n = sizes[fi];
        let mut rf = Rng(seed ^ ((fi as u64 + 1).wrapping_mul(0xA24BAED4963EE407)));
        let mut rs = Rng(seed.wrapping_mul(0x9FB21C651E98DF25) ^ ((fi as u64 + 1).wrapping_mul(0xD6E8FEB86659FD93)));
        // fixed per-folder draws deciding which folder-level scenarios hit this folder
        let u: Vec<f64> = (0..8).map(|_| rs.f()).collect();
        if kinds[fi] {
            screen_no += 1;
            let span = rf.range(20.0, 200.0);
            let t = shoot_times(&mut rf, starts[fi], n, span);
            let fat = hit(u[6], r_fat);
            let photos: Vec<MPhoto> = t.iter().enumerate().map(|(i, &ti)| {
                let mut m = round_trip(ti.floor() as i64);
                if fat {
                    m -= m.rem_euclid(2);
                }
                MPhoto { name: format!("Screenshot {:04}.png", i + 1), kind: -2, e: None, m, tag: 0 }
            }).collect();
            out.push(MFolder { name: format!("Screens {screen_no:04}"), photos });
            continue;
        }
        let span_days = if one { 30.0 } else { (rf.range(0.05, 3.0) * (n as f64 / 200.0).sqrt()).clamp(0.04, 6.0) };
        let cam_a = { let r = rf.f(); if r < 0.5 { 0 } else if r < 0.8 { 1 } else { 2 } };
        let t = shoot_times(&mut rf, starts[fi], n, span_days);
        // the single camera folder keeps the common case (no clock difference); the library carries
        // the per-shoot differences
        let d_a = if one { let _ = clock_diff(&mut rf); 0 } else { clock_diff(&mut rf) };
        let start_a = rf.int(1, (9999 - n as i64).max(1));
        let wt_seed = rf.next_u64();
        let mut raw = Raw { cam: vec![cam_a; n], t: t.clone(), c: vec![0.0; n], e_shift: vec![0; n], m_shift: vec![0; n] };
        let mut d = vec![d_a; n];
        let merged = hit(u[3], r_merge);
        let mut start_b = 1;
        if merged {
            let cam_b = (cam_a + 1 + rs.int(0, 1) as usize) % 3;
            let share = rs.range(0.2, 0.5);
            let skew = if rs.chance(0.5) { rs.int(60, 600) * rs.sign() } else { 3600 * rs.sign() };
            let d_b = clock_diff(&mut rs);
            start_b = rs.int(1, (9999 - n as i64).max(1));
            #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
            for i in 0..n {
                if rs.chance(share) {
                    raw.cam[i] = cam_b;
                    raw.e_shift[i] = skew;
                    raw.m_shift[i] = skew;
                    d[i] = d_b;
                }
            }
        }
        // write completion times per camera (a queue)
        let mut rw = Rng(wt_seed);
        #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
        for ci in 0..3 {
            let idx: Vec<usize> = (0..n).filter(|&i| raw.cam[i] == ci).collect();
            if idx.is_empty() {
                continue;
            }
            let ts: Vec<f64> = idx.iter().map(|&i| raw.t[i]).collect();
            let cs = write_times(&mut rw, &ts, cams[ci].write_s);
            for (k, &i) in idx.iter().enumerate() {
                raw.c[i] = cs[k];
            }
        }
        if hit(u[5], r_clock) {
            let p = (n as f64 * rs.range(0.2, 0.8)) as usize;
            let r = rs.f();
            let delta = if r < 0.4 { 3600 * rs.int(1, 9) * rs.sign() } else if r < 0.7 { 3600 * rs.sign() } else { 60 * rs.int(1, 30) * rs.sign() };
            let camera_clock = rs.chance(0.5);
            for i in p..n {
                raw.e_shift[i] += delta;
                if camera_clock {
                    raw.m_shift[i] += delta;
                }
            }
        }
        // names: a counter per camera in capture order
        let wrap = hit(u[4], r_wrap);
        let mut names = vec![String::new(); n];
        if one && wrap {
            // a real 4-digit counter on 16,775 photos wraps at 9999; a repeated number is kept by the
            // copy as "name (2)"
            let s0 = rs.int(3000, 9000);
            let mut seen = std::collections::HashMap::new();
            for i in 0..n {
                let c = ((s0 - 1 + i as i64) % 9999) + 1;
                let nm = format!("{}{:04}", cams[raw.cam[i]].prefix, c);
                let cnt = seen.entry(nm.clone()).or_insert(0);
                *cnt += 1;
                names[i] = if *cnt > 1 { format!("{nm} ({cnt}).JPG") } else { format!("{nm}.JPG") };
            }
        } else {
            #[expect(clippy::needless_range_loop, reason = "an iterator rewrite would move the bounds check ahead of the loop body; the indexed loop stays as written")]
            for ci in 0..3 {
                let idx: Vec<usize> = (0..n).filter(|&i| raw.cam[i] == ci).collect();
                if idx.is_empty() {
                    continue;
                }
                let k = idx.len() as i64;
                let start = if one {
                    1
                } else if ci == cam_a {
                    if wrap { 10000 - ((k as f64) * rs.range(0.1, 0.9)) as i64 } else { start_a }
                } else {
                    start_b
                };
                for (j, &i) in idx.iter().enumerate() {
                    let mut c = start + j as i64;
                    if c > 9999 && !one {
                        c -= 9999;
                    }
                    names[i] = if one { format!("{}{:05}.JPG", cams[ci].prefix, c) } else { format!("{}{:04}.JPG", cams[ci].prefix, c) };
                }
            }
        }
        let copy = hit(u[2], r_copy);
        let fat = hit(u[6], r_fat);
        let mut photos: Vec<MPhoto> = (0..n).map(|i| {
            let e = raw.t[i].floor() as i64 + raw.e_shift[i];
            let m = raw.c[i].floor() as i64 + raw.m_shift[i] + d[i];
            MPhoto { name: names[i].clone(), kind: cams[raw.cam[i]].block, e: Some(e), m, tag: 0 }
        }).collect();
        if r_edit > 0.0 {
            for p in photos.iter_mut() {
                let (a, b, c) = (rs.f(), rs.f(), rs.int(0, 86399));
                if a < r_edit {
                    let days = (b * (180f64).ln()).exp();
                    p.m += (days * 86400.0) as i64 + c;
                    p.tag = 1;
                }
            }
        }
        let last_t = raw.t.iter().cloned().fold(f64::MIN, f64::max) as i64;
        if r_exp > 0.0 {
            let t_exp = last_t + rs.int(3600, 60 * 86400);
            let suffix_style = rs.chance(0.5);
            let mut extra = Vec::new();
            let mut j = 0;
            for p in photos.iter() {
                let (a, keep) = (rs.f(), rs.chance(0.7));
                if a < r_exp {
                    j += 1;
                    let name = if suffix_style { p.name.replace(".JPG", "-Edit.jpg") } else { format!("Export_{j:04}.jpg") };
                    extra.push(MPhoto { name, kind: if keep { p.kind } else { -1 }, e: if keep { p.e } else { None }, m: t_exp + 2 * j as i64, tag: 2 });
                }
            }
            photos.extend(extra);
        }
        photos.sort_by(|a, b| nat_cmp(&a.name, &b.name));
        if copy {
            let t_copy = last_t + rs.int(600, 400 * 86400);
            for (i, p) in photos.iter_mut().enumerate() {
                p.m = t_copy + (i as f64 * 0.03) as i64;
            }
        }
        for p in photos.iter_mut() {
            let mut m = round_trip(p.m);
            if fat {
                m -= m.rem_euclid(2);
            }
            p.m = m;
        }
        out.push(MFolder { name: format!("Shoot {:04}", fi + 1), photos });
    }
    out.sort_by(|a, b| nat_cmp(&a.name, &b.name));
    let _ = n_total;
    out
}
