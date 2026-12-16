//! Tests of `date_cache_format.rs`, mounted from it as `tests`: version 3's round trip, keys, the old
//! versions' read rules, damage, the size cap and the atomic write.
use super::*;
use super::super::{classify_date_cache_with, date_cache_name_hash, encode_date_cache,
    write_date_cache_with, DateCacheState, TakenRow, DATE_CACHE_NAME};
use std::time::{Duration, UNIX_EPOCH};

fn stamp() -> SystemTime { UNIX_EPOCH + Duration::new(1_700_000_000, 123_456_700) }
fn row(path: &str, date: Option<i64>, shape: u8) -> ReadRow {
    ReadRow::from_read(Path::new(path), stamp(), date, shape).unwrap()
}
fn sample() -> Cache {
    Cache { flags: TREE | 0x80, rows: vec![row("year/event/B.heic", None, 3),
        row("A.jpg", Some(-86_400), 1), row("year/event/A.jpg", Some(1_600_000_000), 255)] }
}

/// FALSIFIER B4-V3-fields: zero the encoded shape byte (round-trip and wire offsets fail).
#[test]
fn version_3_round_trips_flag_folder_shape_and_exact_times() {
    let mut cache = sample();
    let bytes = encode(&cache).unwrap();
    assert_eq!(bytes.len(), 40 + 3 * 40);
    assert_eq!(&bytes[..16], DATE_CACHE_MAGIC);
    assert_eq!(&bytes[16..20], &3u32.to_le_bytes());
    assert_eq!(&bytes[20..24], &3u32.to_le_bytes());
    assert_eq!(&bytes[32..36], &(TREE | 0x80).to_le_bytes());
    assert_eq!(&bytes[36..40], &[0; 4]);
    cache.rows.sort_unstable();
    let restored = decode(&bytes).unwrap();
    assert_eq!(restored, cache);
    assert!(restored.is_tree());
    for (data, row) in bytes[40..].chunks_exact(40).zip(&cache.rows) {
        assert_eq!(&data[..8], &row.key.to_le_bytes());
        assert_eq!(&data[8..16], &row.modified.to_le_bytes());
        assert_eq!(&data[16..24], &row.date.unwrap_or(i64::MIN).to_le_bytes());
        assert_eq!(&data[24..32], &row.folder.to_le_bytes());
        assert_eq!(data[32], row.shape);
        assert_eq!(&data[33..40], &[0; 7]);
    }
    assert_eq!(restored.date_of(Path::new("year/event/B.heic"), stamp()), Some(None));
    assert_eq!(restored.date_of(Path::new("A.jpg"), stamp()), Some(Some(-86_400)));
    assert_eq!(restored.date_of(Path::new("A.jpg"), stamp() + Duration::from_nanos(100)), None);
    assert_eq!(restored.row(relative_hash(Path::new("A.jpg")).unwrap()).unwrap().date, Some(-86_400));
    assert!(!bytes.windows(5).any(|s| s == b"event"));
    assert_eq!(encode(&restored).unwrap(), bytes);
    let empty = Cache { flags: 0, rows: vec![] };
    assert_eq!(encode(&empty).unwrap().len(), 40);
    assert_eq!(decode(&encode(&empty).unwrap()), Some(empty));
}

/// FALSIFIER B4-V3-key: hash only the filename instead of the joined relative components.
#[test]
fn relative_keys_share_direct_child_identity_and_distinguish_subfolders() {
    let direct = row("A.jpg", Some(1), 0);
    assert_eq!(direct.key, date_cache_name_hash(Path::new("A.jpg")).unwrap());
    assert_eq!(direct.folder, fnv1a64(b""));
    let a = row("year/first/A.jpg", Some(1), 0);
    let b = row("year/second/A.jpg", Some(1), 0);
    assert_ne!(a.key, b.key);
    assert_ne!(a.folder, b.folder);
    assert_eq!(a.key, fnv1a64(b"year/first/A.jpg"));
    assert_eq!(a.folder, fnv1a64(b"year/first"));
    #[cfg(windows)]
    assert_eq!(row(r"year\first\A.jpg", Some(1), 0), a);
    for invalid in ["../A.jpg", "/A.jpg", "year/../A.jpg"] {
        assert!(ReadRow::from_read(Path::new(invalid), stamp(), Some(1), 0).is_none());
    }
    assert!(ReadRow::from_read(Path::new(""), stamp(), Some(1), 0).is_none());
}

/// FALSIFIER B4-V3-legacy: omit the legacy decoder branch (v1/v2 rows disappear).
#[test]
fn versions_1_and_2_keep_the_existing_read_rules() {
    let rows = [TakenRow { path: "A.jpg".into(), modified: Some(stamp()), date: Some(-42) },
        TakenRow { path: "B.jpg".into(), modified: Some(stamp()), date: None }];
    let mut bytes = encode_date_cache(&rows);
    let v2 = decode(&bytes).unwrap();
    assert_eq!(v2.flags, 0);
    assert_eq!(v2.rows.len(), 2);
    assert!(v2.rows.iter().all(|r| r.shape == 0 && r.folder == fnv1a64(b"")));
    assert_eq!(v2.date_of(Path::new("A.jpg"), stamp()), Some(Some(-42)));
    assert_eq!(v2.date_of(Path::new("B.jpg"), stamp()), Some(None));
    bytes[16..20].copy_from_slice(&1u32.to_le_bytes());
    let v1 = decode(&bytes).unwrap();
    assert_eq!(v1.rows.len(), 1);
    assert_eq!(v1.date_of(Path::new("A.jpg"), stamp()), Some(Some(-42)));
    assert_eq!(v1.date_of(Path::new("B.jpg"), stamp()), None);
    assert_eq!(decode(&encode(&v2).unwrap()), Some(v2));
}

/// FALSIFIER B4-V3-integrity: bypass the body checksum comparison.
#[test]
fn damaged_version_3_is_only_a_cache_miss() {
    let good = encode(&sample()).unwrap();
    for len in [0, 16, 32, 39, good.len() - 1] { assert!(decode(&good[..len]).is_none()); }
    for at in [0, 16, 20, 24, 40, 72] {
        let mut bytes = good.clone(); bytes[at] ^= 0x40;
        assert!(decode(&bytes).is_none(), "changed byte {at}");
    }
    let mut reversed = good.clone();
    reversed[40..80].copy_from_slice(&good[120..160]);
    reversed[120..160].copy_from_slice(&good[40..80]);
    let checksum = fnv1a64(&reversed[40..]);
    reversed[24..32].copy_from_slice(&checksum.to_le_bytes());
    assert!(decode(&reversed).is_none(), "the sorted-key promise is checked");
}

/// FALSIFIER B4-V3-cap: bypass the reader byte cap (a valid but oversized body is accepted).
#[test]
fn version_3_holds_a_million_rows_and_has_a_40_mib_read_cap() {
    assert_eq!(max_bytes(3), 40 * 1024 * 1024);
    assert_eq!(max_bytes(1), 16 * 1024 * 1024);
    assert_eq!(max_bytes(2), 16 * 1024 * 1024);
    let mut cache = Cache { flags: TREE, rows: (0..MAX_ROWS).map(|i| ReadRow { key: i as u64,
        modified: 1, date: Some(42), folder: 7, shape: 2 }).collect() };
    let mut bytes = encode(&cache).unwrap();
    assert_eq!(bytes.len(), 40_000_040);
    assert_eq!(decode(&bytes).unwrap(), cache);
    cache.rows.push(cache.rows[0]);
    assert!(encode(&cache).is_none(), "larger trees are not remembered");
    // Structurally valid and correctly checksummed, one row over the byte cap. This detects
    // removal of the cap, rather than relying on the malformed-count check to reject it.
    let over = ((MAX_BYTES as usize - HEADER) / ROW) + 1;
    bytes.resize(HEADER + over * ROW, 0);
    bytes[20..24].copy_from_slice(&(over as u32).to_le_bytes());
    for (i, data) in bytes[HEADER..].chunks_exact_mut(ROW).enumerate() {
        data[..8].copy_from_slice(&(i as u64).to_le_bytes());
    }
    let checksum = fnv1a64(&bytes[HEADER..]);
    bytes[24..32].copy_from_slice(&checksum.to_le_bytes());
    assert!(decode(&bytes).is_none(), "never decode past 40 MiB");
}

struct Temp(std::path::PathBuf);
impl Temp {
    fn new() -> Self {
        let p = std::env::temp_dir().join(format!("falcon-v3-format-{}", std::process::id()));
        std::fs::create_dir(&p).unwrap();
        Self(p)
    }
}
impl Drop for Temp {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

/// FALSIFIER B4-V3-write: return success without passing the whole file to the shared writer.
/// FALSIFIER B4-V3-classify: apply the old 16 MiB cap to every version in the classifier.
#[test]
fn version_3_writes_whole_files_through_the_existing_atomic_door() {
    let dir = Temp::new();
    let file = dir.0.join(DATE_CACHE_NAME);
    let cache = sample();
    assert!(write(&dir.0, &cache));
    assert_eq!(std::fs::read(&file).unwrap(), encode(&cache).unwrap());
    let small = Cache { flags: 0, rows: vec![row("only.jpg", None, 0)] };
    assert!(write(&dir.0, &small));
    assert_eq!(std::fs::read(&file).unwrap(), encode(&small).unwrap(), "replacement is the whole file");
    assert_eq!(std::fs::read_dir(&dir.0).unwrap().count(), 1, "no temporary file remains");
    // Classifier identifies even a damaged body's owner. Sparse size exercises the new version
    // allowance without a second million-row allocation or any photo file.
    std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_len(20 * 1024 * 1024).unwrap();
    assert_eq!(classify_date_cache_with(&dir.0, |_| false), DateCacheState::Ours);
    assert_eq!(classify_date_cache_with(&dir.0, |_| true), DateCacheState::LeaveAlone);
    assert!(!write_date_cache_with(&dir.0, b"x", |_| true, |_, _| panic!("cloud file opened")));
    assert!(write(&dir.0, &cache), "large v3 can be replaced by a complete smaller file");
    std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_len(MAX_BYTES + 1).unwrap();
    assert_eq!(classify_date_cache_with(&dir.0, |_| false), DateCacheState::LeaveAlone);
    // A legacy file over its own cap is still untouched, as the old safety tests require.
    std::fs::write(&file, encode_date_cache(&[])).unwrap();
    std::fs::OpenOptions::new().write(true).open(&file).unwrap().set_len(DATE_CACHE_MAX_BYTES + 1).unwrap();
    assert_eq!(classify_date_cache_with(&dir.0, |_| false), DateCacheState::LeaveAlone);
    std::fs::write(&file, b"These are the person's own notes, not a Falcon cache.").unwrap();
    let foreign = std::fs::read(&file).unwrap();
    assert!(!write(&dir.0, &cache));
    assert_eq!(std::fs::read(&file).unwrap(), foreign);
    assert!(!write(&dir.0.join("missing"), &cache));
}
