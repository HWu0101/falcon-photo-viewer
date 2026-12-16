//! Compatibility with the photo view's Date taken pass on the one cache writer FIFO.
//! Legacy-only files retain v2 behavior; an existing v3 file retains flags and every unread row.
use super::{date_cache_format as format, TakenRow, WriteMsg};
use std::{collections::HashSet, io::Read, path::Path};

/// `rows` ends with exactly `read_new` actual reads. Earlier rows came from memory or disk and
/// cannot replace another writer's newer values. Kept separate from the pass's display result.
pub(super) fn submit(dir: &Path, rows: Vec<TakenRow>, read_new: usize, photos: usize) -> bool {
    let pending = super::DATE_CACHE_PENDING.lock().unwrap_or_else(|e| e.into_inner());
    if pending.refuses_write(dir) { return false; }
    let message = WriteMsg::TakenDateCache { dir: dir.to_path_buf(), rows, read_new, photos };
    let fallback = match super::WRITER.get() {
        Some(writer) => writer.tx.send(message).err().map(|e| e.0),
        None => Some(message),
    };
    if let Some(WriteMsg::TakenDateCache { dir, rows, read_new, photos }) = fallback {
        commit(&dir, &rows, read_new, photos);
    }
    true
}

/// Reload on the writer, after earlier Library transactions. No new format or write door.
pub(super) fn commit(dir: &Path, rows: &[TakenRow], read_new: usize, photos: usize) -> bool {
    let state = super::classify_date_cache(dir);
    if !super::date_cache_should_write(state, photos, read_new, rows.len(), true) { return false; }
    let current = super::load_date_cache_bytes_with(dir, falcon_decode::metadata_is_cloud_placeholder);
    if state == super::DateCacheState::Ours && current.is_none() { return false; }
    let v3 = current.as_ref().is_some_and(|bytes| bytes.get(16..20) == Some(&format::VERSION.to_le_bytes()));
    let bytes = if v3 {
        // Damaged v3 rows cannot be preserved: leave that file alone until a Library read rewrites it.
        let Some(mut cache) = current.as_deref().and_then(format::decode) else { return false; };
        let Some(start) = rows.len().checked_sub(read_new) else { return false; };
        let updates: Vec<_> = rows[start..].iter().filter_map(|r| {
            format::ReadRow::from_read(r.path.strip_prefix(dir).ok()?, r.modified?, r.date, 0)
        }).collect();
        let replaced: HashSet<_> = updates.iter().map(|r| r.key).collect();
        cache.rows.retain(|r| !replaced.contains(&r.key));
        cache.rows.extend(updates);
        let Some(bytes) = format::encode(&cache) else { return false; };
        bytes
    } else {
        super::encode_date_cache(rows)
    };
    super::write_date_cache(dir, &bytes)
}

/// Name/close selection, executed on the writer immediately before the one delete door.
/// Read only the classified header: even a damaged tree body must not lose its tree flag.
fn removal_wanted_with(dir: &Path, cloud: impl Fn(&std::fs::Metadata) -> bool) -> bool {
    if super::classify_date_cache_with(dir, cloud) != super::DateCacheState::Ours { return false; }
    let mut header = [0u8; format::HEADER];
    let Ok(mut file) = std::fs::File::open(dir.join(super::DATE_CACHE_NAME)) else { return false; };
    if file.read_exact(&mut header[..20]).is_err() { return false; }
    if u32::from_le_bytes(header[16..20].try_into().expect("four bytes")) != format::VERSION { return true; }
    if file.read_exact(&mut header[20..]).is_err() { return false; }
    u32::from_le_bytes(header[32..36].try_into().expect("four bytes")) & format::TREE == 0
}

pub(super) fn removal_wanted(dir: &Path) -> bool {
    removal_wanted_with(dir, falcon_decode::metadata_is_cloud_placeholder)
}

#[cfg(test)]
#[path = "date_cache_taken_tests.rs"]
mod tests;
