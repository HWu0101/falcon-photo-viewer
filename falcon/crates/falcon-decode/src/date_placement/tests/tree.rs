// The owner's tree shapes (14 November): a made-up library of phones and cameras, every number MADE UP.
//   Case 1: `Apple/` at the top (2024 and 2025 phone photos; a subfolder per phone, or everything in one
//           folder) beside `2025/` and `2026/` holding event folders with camera folders only.
//   Case 2: `2026/2026 Apple/` (that year's phone photos, both phones, one folder) beside the events.
//   Case 3: in some 2026 events the owner's iPhone photos sit in `Event/iPhone` beside the cameras; in
//           some events of both years a second phone brand whose names carry the date (`Event/Galaxy`,
//           `YYYYMMDD_HHMMSS.jpg`).
//   Camera folders at two depths: `Event/100CANON` or `Event/EOS R5 II/100CANON` (+ `101CANON` in a few);
//   a second camera `Event/100_FUJI` or `Event/X-T5/100_FUJI`.
// File times of the phones in three variants: shooting time, one export / download per batch, a mix.
use super::common::*;
use super::model::{self, MFolder, MPhoto};
use std::collections::{BTreeMap, HashMap};

pub const K_HEIC: [i32; 2] = [10, 11]; // HEIC templates of phone A and phone B
pub const K_CAM_A: i32 = 0;
pub const K_CAM_B: i32 = 2;
pub const K_BRAND: i32 = 1; // the date-named phone: a JPEG with an EXIF date
pub const SRC_CAM: u8 = 0;
pub const SRC_IPHONE: u8 = 1;
pub const SRC_SHOT: u8 = 2; // screenshot (PNG, no date)
pub const SRC_SAVED: u8 = 3; // saved from an app (JPEG, no date)
pub const SRC_BRAND: u8 = 4;
pub const SRC_RECV: u8 = 5; // received from someone: an older capture date
pub const SRC_EDIT: u8 = 6; // IMG_E1234: the phone's edited copy

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Var {
    Shoot,
    Batch,
    Mix,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape {
    PhoneMonth,
    PeopleMonth,
    DeviceMonth,
    Flat,
}

pub struct Tree {
    pub folders: Vec<MFolder>, // leaf folders; name = path relative to the root, '/' separated
    pub event_of: Vec<i32>,    // truth: the event a folder belongs to, -1 = a phone folder outside events
    pub src: Vec<Vec<u8>>,
    pub ids: Vec<Vec<u32>>,    // item id per photo (the same item in every shape)
    pub truth: Vec<Vec<i64>>,  // the capture date, or for a picture with none, when it was made
}

struct Item {
    owner: u8, // 0, 1, 2 the iPhones A, B, C; 9 the date-named phone
    t: i64,     // when it was taken (screenshot / saved picture: made)
    saved: i64, // when it was saved to the phone (a received photo: later than its capture date)
    e: Option<i64>,
    kind: i32,
    src: u8,
    abroad: i64,
    edited: i64, // an edited copy: written this many seconds after the original
    event: i32,
    num: i64,
}

fn day0(y: i32, m: u32, d: u32) -> i64 {
    exif_datetime_epoch(&format!("{y:04}:{m:02}:{d:02} 00:00:00")).unwrap()
}
fn ymd(t: i64) -> (i32, u32, u32) {
    let d = chrono::DateTime::from_timestamp(t, 0).unwrap().naive_utc().date();
    use chrono::Datelike;
    (d.year(), d.month(), d.day())
}

pub fn build(var: Var, shape: Shape, seed: u64) -> Tree {
    let mut rng = Rng(seed);
    // ---- events (2025, 2026 until October) ----
    struct Ev {
        name: String,
        year: i32,
        t0: i64,
        t1: i64,
        case3: bool,
    }
    let mut evs: Vec<Ev> = Vec::new();
    let mut cam_photos: Vec<(usize, String, MPhoto)> = Vec::new(); // (event, sub path, photo)
    for (y, n_ev, end) in [(2025, 36usize, day0(2025, 12, 31)), (2026, 30, day0(2026, 10, 31))] {
        let a = day0(y, 1, 1) as f64;
        let mut starts: Vec<f64> = (0..n_ev).map(|_| rng.range(a, end as f64)).collect();
        starts.sort_by(|x, z| x.partial_cmp(z).unwrap());
        let mut prev_end = f64::MIN;
        let mut no = 0;
        for s0 in starts {
            let s = s0.max(prev_end + 12.0 * 3600.0);
            let dur_days = (rng.range((2.0f64 / 24.0).ln(), 3.0f64.ln())).exp();
            let ei = evs.len();
            no += 1;
            let (yy, mm, dd) = ymd(s as i64);
            if yy != y {
                break;
            }
            let n_a = ((220f64.ln() + 0.7 * rng.normal()).exp()).clamp(30.0, 1500.0) as usize;
            let two = rng.chance(0.35);
            let ta = model::shoot_times(&mut rng, s, n_a, dur_days);
            let tb = if two {
                let nb = ((n_a as f64) * rng.range(0.3, 0.6)).max(10.0) as usize;
                let sb = s + rng.range(-1800.0, 1800.0);
                model::shoot_times(&mut rng, sb, nb, dur_days)
            } else {
                Vec::new()
            };
            let fat = rng.chance(0.5);
            for (cam, ts) in [(0, &ta), (1, &tb)] {
                if ts.is_empty() {
                    continue;
                }
                let deep = rng.chance(0.5);
                let cards = cam == 0 && deep && ts.len() >= 60 && rng.chance(0.3);
                let split = if cards { (ts.len() as f64 * rng.range(0.3, 0.7)) as usize } else { usize::MAX };
                let wc = model::write_times(&mut rng, ts, if cam == 0 { (0.12, 0.2) } else { (0.15, 0.35) });
                let cd = model::clock_diff(&mut rng);
                let start_no = rng.int(1, (9999 - ts.len() as i64).max(1));
                for (j, &t) in ts.iter().enumerate() {
                    let e = t.floor() as i64;
                    let mut m = wc[j].floor() as i64 + cd;
                    let mut tag = 0;
                    if rng.chance(0.01) {
                        m += (rng.range(0.0, 180f64.ln())).exp() as i64 * 86400 + rng.int(0, 86399);
                        tag = 1;
                    }
                    let mut m = model::round_trip(m);
                    if fat {
                        m -= m.rem_euclid(2);
                    }
                    let c = start_no + j as i64;
                    let (sub, name, kind) = if cam == 0 {
                        let card = if j >= split { "101CANON" } else { "100CANON" };
                        (if deep { format!("EOS R5 II/{card}") } else { card.to_string() }, format!("IMG_{c:04}.JPG"), K_CAM_A)
                    } else {
                        (if deep { "X-T5/100_FUJI".to_string() } else { "100_FUJI".to_string() }, format!("DSCF{c:04}.JPG"), K_CAM_B)
                    };
                    cam_photos.push((ei, sub, MPhoto { name, kind, e: Some(e), m, tag }));
                }
            }
            let all: Vec<f64> = ta.iter().chain(tb.iter()).copied().collect();
            let t0 = all.iter().cloned().fold(f64::MAX, f64::min).floor() as i64;
            let t1 = all.iter().cloned().fold(f64::MIN, f64::max).floor() as i64;
            prev_end = t1 as f64;
            evs.push(Ev { name: format!("{yy:04}-{mm:02}-{dd:02} Event {no:02}"), year: y, t0, t1, case3: y == 2026 && rng.chance(0.3) });
        }
    }
    // ---- phones: three iPhones over several years, one Apple folder in one of four shapes ----
    // phone A 2022-01 .. 2024-09 (then replaced by C), phone B 2022-06 .. 2026-10, phone C 2024-09 .. 2026-10
    let mut items: Vec<Item> = Vec::new();
    let in_event = |t: i64, evs: &[Ev]| evs.iter().position(|e| t >= e.t0 && t <= e.t1);
    let phones = [(0u8, day0(2022, 1, 1), day0(2024, 9, 15), 0.25), (1u8, day0(2022, 6, 1), day0(2026, 10, 31), 0.2), (2u8, day0(2024, 9, 15), day0(2026, 10, 31), 0.25)];
    for &(ph, start, end, p_reg) in &phones {
        let kind = K_HEIC[(ph as usize) % 2];
        let mut d = start;
        while d < end {
            let abroad = if rng.chance(0.03) { 3600 * rng.int(1, 10) * rng.sign() } else { 0 };
            if rng.chance(p_reg) {
                for _ in 0..rng.int(1, 2) {
                    let n = ((5f64.ln() + 0.9 * rng.normal()).exp()).clamp(1.0, 120.0) as usize;
                    let mut t = d as f64 + rng.range(8.0 * 3600.0, 21.0 * 3600.0);
                    for _ in 0..n {
                        let ti = t as i64;
                        if in_event(ti, &evs).is_none() {
                            items.push(Item { owner: ph, t: ti, saved: ti, e: Some(ti), kind, src: SRC_IPHONE, abroad, edited: 0, event: -1, num: 0 });
                        }
                        let r = rng.f();
                        t += if r < 0.6 { rng.range(1.0, 20.0) } else if r < 0.95 { rng.range(20.0, 600.0) } else { rng.range(600.0, 3600.0) };
                    }
                }
            }
            if rng.chance(0.2) {
                for _ in 0..rng.int(1, 4) {
                    let t = d + rng.int(7 * 3600, 86399);
                    items.push(Item { owner: ph, t, saved: t, e: None, kind: -2, src: SRC_SHOT, abroad, edited: 0, event: -1, num: 0 });
                }
            }
            if rng.chance(0.08) {
                for _ in 0..rng.int(1, 2) {
                    let t = d + rng.int(7 * 3600, 86399);
                    items.push(Item { owner: ph, t, saved: t, e: None, kind: -1, src: SRC_SAVED, abroad, edited: 0, event: -1, num: 0 });
                }
            }
            if rng.chance(0.03) {
                // a photo received from someone (AirDrop, messages): an older capture date, saved now
                let t = d + rng.int(8 * 3600, 86399);
                let e = t - (rng.range(0.0, (3.0f64 * 365.0).ln())).exp() as i64 * 86400 - rng.int(0, 86399);
                items.push(Item { owner: ph, t, saved: t, e: Some(e), kind: K_HEIC[(ph as usize + 1) % 2], src: SRC_RECV, abroad: 0, edited: 0, event: -1, num: 0 });
            }
            d += 86400;
        }
        for (ei, e) in evs.iter().enumerate() {
            if e.t0 < start || e.t1 > end || !rng.chance(if ph == 1 { 0.4 } else { 0.8 }) {
                continue;
            }
            let n = rng.int(if ph == 1 { 3 } else { 5 }, if ph == 1 { 30 } else { 60 });
            for _ in 0..n {
                let t = rng.int(e.t0, e.t1);
                items.push(Item { owner: ph, t, saved: t, e: Some(t), kind, src: SRC_IPHONE, abroad: 0, edited: 0, event: ei as i32, num: 0 });
            }
        }
    }
    for (ei, e) in evs.iter().enumerate() {
        if rng.chance(0.2) {
            for _ in 0..rng.int(10, 80) {
                let t = rng.int(e.t0, e.t1);
                items.push(Item { owner: 9, t, saved: t, e: Some(t), kind: K_BRAND, src: SRC_BRAND, abroad: 0, edited: 0, event: ei as i32, num: 0 });
            }
        }
    }
    items.sort_by_key(|i| (i.owner, i.saved));
    // counters: one per phone, in the order files were saved; a video takes a number now and then;
    // 9999 is followed by 0001
    for ph in 0..3u8 {
        // B's counter is set so that it meets C's around 2025 (two phones, the same numbers, one month)
        let mut counter = [rng.int(1, 9999), 6900, 1][ph as usize];
        for it in items.iter_mut().filter(|i| i.owner == ph) {
            if it.src == SRC_IPHONE && rng.chance(0.06) {
                counter = counter % 9999 + 1;
            }
            it.num = counter;
            counter = counter % 9999 + 1;
        }
    }
    // edited copies in the phone's own style: IMG_E1234 beside IMG_1234, same capture date, written later
    let mut extra = Vec::new();
    for it in items.iter() {
        if it.src == SRC_IPHONE && it.owner < 3 && rng.chance(0.03) {
            let delay = (rng.range((3600f64).ln(), (60.0f64 * 86400.0).ln())).exp() as i64;
            extra.push(Item { owner: it.owner, t: it.t, saved: it.saved, e: it.e, kind: it.kind, src: SRC_EDIT, abroad: it.abroad, edited: delay, event: it.event, num: it.num });
        }
    }
    items.extend(extra);
    items.sort_by_key(|i| (i.owner, i.saved, i.src == SRC_EDIT));
    // ---- names, file times, folders ----
    let mut rec: Vec<(usize, String, String, MPhoto, u8)> = Vec::new(); // (item id, folder, name, photo, src)
    // month-folder overflow: a phone-style or people-style month folder takes at most CAP files, then the
    // next one opens (`_a`, `_b` / ` (1)`, ` (2)`), in the order the files were saved (all phones)
    const CAP: usize = 150;
    let mut month_fill: HashMap<String, usize> = HashMap::new();
    let mut order: Vec<usize> = (0..items.len()).filter(|&i| items[i].owner < 3).collect();
    order.sort_by_key(|&i| (items[i].saved, items[i].owner, items[i].src == SRC_EDIT));
    let mut month_folder: HashMap<usize, String> = HashMap::new();
    let mut last_folder: HashMap<(u8, u16), String> = HashMap::new(); // an edited copy goes beside its original
    for &i in &order {
        let it = &items[i];
        let (y, mo, _) = ymd(it.saved);
        let dev = format!("iPhone {}", ["A", "B", "C"][it.owner as usize]);
        if it.src == SRC_EDIT {
            if let Some(f) = last_folder.get(&(it.owner, it.num as u16)) {
                month_folder.insert(i, f.clone());
                continue;
            }
        }
        let key = match shape {
            Shape::PhoneMonth | Shape::PeopleMonth => format!("{y:04}{mo:02}"),
            Shape::DeviceMonth => format!("{dev}/{y:04}{mo:02}"),
            Shape::Flat => String::new(),
        };
        let fill = month_fill.entry(key.clone()).or_insert(0);
        let part = *fill / CAP;
        *fill += 1;
        let f = match shape {
            Shape::PhoneMonth => format!("Apple/{y:04}{mo:02}_{}", if part == 0 { '_' } else { (b'a' + (part - 1) as u8) as char }),
            Shape::PeopleMonth => if part == 0 { format!("Apple/{y:04}-{mo:02}") } else { format!("Apple/{y:04}-{mo:02} ({part})") },
            Shape::DeviceMonth => if part == 0 { format!("Apple/{dev}/{y:04}-{mo:02}") } else { format!("Apple/{dev}/{y:04}-{mo:02} ({part})") },
            Shape::Flat => "Apple".to_string(),
        };
        last_folder.insert((it.owner, it.num as u16), f.clone());
        month_folder.insert(i, f);
    }
    // batches of file times per phone: periods of 30 to 120 days, each exported / downloaded once
    for owner in [0u8, 1, 2, 9] {
        let idx: Vec<usize> = (0..items.len()).filter(|&i| items[i].owner == owner).collect();
        if idx.is_empty() {
            continue;
        }
        let first = items[idx[0]].saved;
        let last = idx.iter().map(|&i| items[i].saved + items[i].edited).max().unwrap();
        let mut bounds = vec![first - 1];
        while *bounds.last().unwrap() < last {
            let b = bounds.last().unwrap() + rng.int(30, 120) * 86400;
            bounds.push(b);
        }
        let bt: Vec<i64> = bounds.iter().skip(1).map(|&b| b + rng.int(0, 14) * 86400 + rng.int(9 * 3600, 22 * 3600)).collect();
        let keep_shoot: Vec<bool> = bt.iter().map(|_| rng.chance(0.5)).collect();
        let mut in_batch: HashMap<usize, i64> = HashMap::new();
        for &i in &idx {
            let it = &items[i];
            let written = it.saved + it.edited;
            let b = (bounds.partition_point(|&x| x < written) - 1).min(bt.len() - 1);
            let k = in_batch.entry(b).or_insert(0);
            let batch_m = bt[b] + *k / 20;
            *k += 1;
            let shoot_m = written - it.abroad + rng.int(0, 1);
            let m = model::round_trip(match var {
                Var::Shoot => shoot_m,
                Var::Batch => batch_m,
                Var::Mix => if keep_shoot[b] { shoot_m } else { batch_m },
            });
            let name = if owner == 9 {
                let (y, mo, d) = ymd(it.t);
                let s = it.t.rem_euclid(86400);
                format!("{y:04}{mo:02}{d:02}_{:02}{:02}{:02}.jpg", s / 3600, s / 60 % 60, s % 60)
            } else {
                let ext = match it.src {
                    SRC_SHOT => "PNG",
                    SRC_SAVED => "JPG",
                    _ => "HEIC",
                };
                format!("IMG_{}{:04}.{ext}", if it.src == SRC_EDIT { "E" } else { "" }, it.num)
            };
            let (y, _, _) = ymd(it.t);
            let folder = if owner == 9 {
                let ev = &evs[it.event as usize];
                format!("{}/{}/Galaxy", ev.year, ev.name)
            } else if y == 2026 && owner == 2 && it.event >= 0 && evs[it.event as usize].case3 && (it.src == SRC_IPHONE || it.src == SRC_EDIT) {
                let ev = &evs[it.event as usize];
                format!("{}/{}/iPhone", ev.year, ev.name)
            } else {
                month_folder[&i].clone()
            };
            rec.push((i, folder, name, MPhoto { name: String::new(), kind: it.kind, e: it.e, m, tag: if it.src == SRC_EDIT { 1 } else { 0 } }, it.src));
        }
    }
    let creation: Vec<i64> = items.iter().map(|i| i.t).collect();
    // camera photos get item ids after the phones'
    let base = items.len();
    for (j, (ei, sub, p)) in cam_photos.into_iter().enumerate() {
        let ev = &evs[ei];
        rec.push((base + j, format!("{}/{}/{}", ev.year, ev.name, sub), p.name.clone(), p, SRC_CAM));
    }
    // ---- folders, with the copy tool's " (1)" for a name that is already there ----
    let mut by: BTreeMap<String, Vec<(u32, MPhoto, u8)>> = BTreeMap::new();
    let mut seen: HashMap<(String, String), u32> = HashMap::new();
    for (id, folder, name, mut p, src) in rec {
        let key = (folder.clone(), name.to_ascii_lowercase());
        let c = seen.entry(key).or_insert(0);
        p.name = if *c == 0 {
            name.clone()
        } else {
            let (stem, ext) = name.rsplit_once('.').unwrap();
            format!("{stem} ({c}).{ext}")
        };
        *c += 1;
        by.entry(folder).or_default().push((id as u32, p, src));
    }
    let mut keys: Vec<String> = by.keys().cloned().collect();
    keys.sort_by(|a, b| nat_cmp(a, b));
    let ev_index: HashMap<String, usize> = evs.iter().enumerate().map(|(i, e)| (format!("{}/{}", e.year, e.name), i)).collect();
    let mut t = Tree { folders: Vec::new(), event_of: Vec::new(), src: Vec::new(), ids: Vec::new(), truth: Vec::new() };
    for k in keys {
        let mut v = by.remove(&k).unwrap();
        v.sort_by(|a, b| nat_cmp(&a.1.name, &b.1.name));
        let parts: Vec<&str> = k.split('/').collect();
        let ev = if parts.len() >= 2 { ev_index.get(&format!("{}/{}", parts[0], parts[1])).map(|&x| x as i32).unwrap_or(-1) } else { -1 };
        t.event_of.push(ev);
        t.ids.push(v.iter().map(|x| x.0).collect());
        t.src.push(v.iter().map(|x| x.2).collect());
        t.truth.push(v.iter().map(|x| x.1.e.unwrap_or_else(|| if (x.0 as usize) < base { creation[x.0 as usize] } else { x.1.m })).collect());
        t.folders.push(MFolder { name: k, photos: v.into_iter().map(|x| x.1).collect() });
    }
    t
}

pub fn seed() -> u64 {
    0x0A11_E2026
}
