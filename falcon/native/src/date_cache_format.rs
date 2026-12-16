//! Version 3 of the numeric date cache, shared by the Library walk and Date taken.
//! Write scheduling remains separate. All disk writes reuse the classifier and atomic replacement.

use std::path::{Component, Path};
use std::time::SystemTime;
use super::{date_cache_nanos, decode_date_cache, fnv1a64,
    DATE_CACHE_MAGIC, DATE_CACHE_MAX_BYTES, DATE_CACHE_NO_DATE};
#[cfg(test)]
use super::write_date_cache;

pub(crate) const VERSION: u32 = 3;
pub(crate) const HEADER: usize = 40;
pub(crate) const ROW: usize = 40;
pub(crate) const TREE: u32 = 1;
pub(crate) const MAX_BYTES: u64 = 40 * 1024 * 1024;
/// The designed write capacity; larger trees are not remembered.
pub(crate) const MAX_ROWS: usize = 1_000_000;

pub(crate) fn max_bytes(version: u32) -> u64 {
    if version == VERSION { MAX_BYTES } else { DATE_CACHE_MAX_BYTES }
}

/// Numeric identity only. The empty relative folder is hashed too, so legacy rows can be
/// identified as belonging to the cache's own folder when pruning a walked folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct ReadRow {
    pub key: u64,
    pub modified: i64,
    pub date: Option<i64>,
    pub folder: u64,
    pub shape: u8,
}

impl ReadRow {
    /// Call only for an actual date read (including a read finding no date), never an estimate.
    /// `relative` is the primary photo path relative to the folder holding the cache.
    pub(crate) fn from_read(relative: &Path, modified: SystemTime, date: Option<i64>, shape: u8) -> Option<Self> {
        relative.file_name()?;
        if date == Some(DATE_CACHE_NO_DATE) { return None; }
        Some(Self {
            key: relative_hash(relative)?,
            modified: date_cache_nanos(modified)?,
            date,
            folder: relative_hash(relative.parent()?)?,
            shape,
        })
    }
}

/// Hash normal path components joined by '/', on either OS; a direct child uses exactly today's
/// name bytes. No filesystem access, canonicalisation, case folding, or names in the saved file.
pub(crate) fn relative_hash(relative: &Path) -> Option<u64> {
    let mut joined = String::new();
    for component in relative.components() {
        let Component::Normal(part) = component else { return None; };
        if !joined.is_empty() { joined.push('/'); }
        joined.push_str(&part.to_string_lossy());
    }
    Some(fnv1a64(joined.as_bytes()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Cache {
    pub flags: u32,
    /// Sorted by key, including when translated from either legacy format.
    pub rows: Vec<ReadRow>,
}

impl Cache {
    pub(crate) fn is_tree(&self) -> bool { self.flags & TREE != 0 }

    /// Exact modified-time match. A stale row is separately available through `row` for the
    /// re-saved-photo estimate; it must not be counted as a read of the current file.
    #[cfg(test)]
    pub(crate) fn date_of(&self, relative: &Path, modified: SystemTime) -> Option<Option<i64>> {
        let (key, modified) = (relative_hash(relative)?, date_cache_nanos(modified)?);
        let first = self.rows.partition_point(|r| r.key < key);
        self.rows[first..].iter().take_while(|r| r.key == key)
            .find(|r| r.modified == modified).map(|r| r.date)
    }

    pub(crate) fn row(&self, key: u64) -> Option<&ReadRow> {
        let first = self.rows.partition_point(|r| r.key < key);
        self.rows.get(first).filter(|r| r.key == key)
    }
}

/// Decode only bounded complete files. v1 drops no-date rows; v2 keeps them, exactly as the
/// existing Date taken reader does. Neither legacy format has a tree flag or a shape.
pub(crate) fn decode(bytes: &[u8]) -> Option<Cache> {
    let header = bytes.get(..32)?;
    if &header[..16] != DATE_CACHE_MAGIC { return None; }
    let version = u32::from_le_bytes(header[16..20].try_into().ok()?);
    if bytes.len() as u64 > max_bytes(version) { return None; }
    if version == 1 || version == 2 {
        let old = decode_date_cache(bytes)?;
        let folder = fnv1a64(b"");
        return Some(Cache { flags: 0, rows: old.0.into_iter().map(|(key, modified, date)| ReadRow {
            key, modified, date: (date != DATE_CACHE_NO_DATE).then_some(date), folder, shape: 0,
        }).collect() });
    }
    if version != VERSION { return None; }
    let header = bytes.get(..HEADER)?;
    let count = u32::from_le_bytes(header[20..24].try_into().ok()?) as usize;
    let body = &bytes[HEADER..];
    if body.len() != count.checked_mul(ROW)?
        || u64::from_le_bytes(header[24..32].try_into().ok()?) != fnv1a64(body) { return None; }
    let flags = u32::from_le_bytes(header[32..36].try_into().ok()?);
    let field = |row: &[u8], at: usize| -> [u8; 8] { row[at..at + 8].try_into().expect("eight bytes") };
    let rows: Vec<_> = body.chunks_exact(ROW).map(|row| {
        let date = i64::from_le_bytes(field(row, 16));
        ReadRow { key: u64::from_le_bytes(field(row, 0)), modified: i64::from_le_bytes(field(row, 8)),
            date: (date != DATE_CACHE_NO_DATE).then_some(date), folder: u64::from_le_bytes(field(row, 24)), shape: row[32] }
    }).collect();
    // Binary lookup requires the promised order; corrupt input costs a fresh read.
    if rows.windows(2).any(|pair| pair[0].key > pair[1].key) { return None; }
    Some(Cache { flags, rows })
}

/// Whole-file v3 encoding. A caller supplies only completed reads and retains untouched rows
/// when merging; this format layer has no estimation state. Flags are preserved, including spare bits.
pub(crate) fn encode(cache: &Cache) -> Option<Vec<u8>> {
    if cache.rows.len() > MAX_ROWS || cache.rows.iter().any(|r| r.date == Some(DATE_CACHE_NO_DATE)) { return None; }
    let mut rows = cache.rows.clone();
    rows.sort_unstable();
    let mut bytes = Vec::with_capacity(HEADER + rows.len() * ROW);
    bytes.extend_from_slice(DATE_CACHE_MAGIC);
    bytes.extend_from_slice(&VERSION.to_le_bytes());
    bytes.extend_from_slice(&(rows.len() as u32).to_le_bytes());
    bytes.extend_from_slice(&0u64.to_le_bytes()); // filled from the complete body
    bytes.extend_from_slice(&cache.flags.to_le_bytes());
    bytes.extend_from_slice(&[0; 4]);
    for row in rows {
        bytes.extend_from_slice(&row.key.to_le_bytes());
        bytes.extend_from_slice(&row.modified.to_le_bytes());
        bytes.extend_from_slice(&row.date.unwrap_or(DATE_CACHE_NO_DATE).to_le_bytes());
        bytes.extend_from_slice(&row.folder.to_le_bytes());
        bytes.push(row.shape);
        bytes.extend_from_slice(&[0; 7]);
    }
    let checksum = fnv1a64(&bytes[HEADER..]);
    bytes[24..32].copy_from_slice(&checksum.to_le_bytes());
    Some(bytes)
}

/// Worker-side convenience for a whole cache. Every write goes through the ONE classifier and existing
/// `write_atomic`; a refused encoding or failed write returns false without a notice.
#[cfg(test)]
pub(crate) fn write(dir: &Path, cache: &Cache) -> bool {
    encode(cache).is_some_and(|bytes| write_date_cache(dir, &bytes))
}

#[cfg(test)]
#[path = "date_cache_format_tests.rs"]
mod tests;
