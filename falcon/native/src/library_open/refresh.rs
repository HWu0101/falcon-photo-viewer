//! A member listing reads review state without migration, rescue renames or neighbour downloads.
use super::*;
use std::path::Path;
/// Facts from the same member listing that supplied the ordinary photo list. Keep its
/// original scan order and ratings before the photo window chooses a display order.
pub(crate) struct MemberListing {
    pub(super) metadata: BTreeMap<PathBuf, std::fs::Metadata>,
    pub(super) scan_rows: Vec<(String, u8)>,
}

pub(crate) fn read_member_scan(node:&Node, live_sort:Option<String>, sort_lru:&[(String,String)], sort_cap:usize,
    inline_dates:bool, read:impl FnOnce(&Path)->std::io::Result<falcon_decode::FolderScan>) -> std::io::Result<support::ScanDone> {
    if falcon_decode::file_is_cloud_placeholder(&node.path) {
        return Err(std::io::Error::new(std::io::ErrorKind::WouldBlock,"Library member directory is cloud-only"));
    }
    let folder=PreparedFolder::read(node);
    let json_sort=support::sort_attr_at_rescan(true,live_sort.as_deref(),folder.attrs.sort.as_deref());
    let sort=live_sort.as_deref().and_then(support::decode_sort_spec).unwrap_or_else(|| support::resolve_sort_spec(json_sort.as_deref(),sort_lru,&node.path.display().to_string(),sort_cap));
    let scan=read(&node.path)?;
    let mut shots=scan.shots;
    let scan_rows=shots.iter().map(|s| {
        let saved=folder.photos.get(&s.name).copied().unwrap_or_default();
        let badge=saved.rating.min(5) | (u8::from(saved.flag) << 3) | (u8::from(saved.reject) << 4);
        (s.name.clone(),badge)
    }).collect();
    let source_order=if sort.0==support::SortMethod::Rating {shots.iter().map(|s|s.name.clone()).collect()} else {Vec::new()};
    if inline_dates && sort.0==support::SortMethod::Taken {support::read_dates_inline(&shots,&scan.metadata,support::INLINE_DATE_READS);}
    support::sort_scanned_shots(&mut shots,sort.0,sort.1,&folder.photos,&scan.metadata);
    let (ratings,marks)=support::apply_selection(&folder.photos,&shots);
    let extra=support::selection_leftover(folder.photos,&shots);
    let stamps=support::listing_stamps_of(&scan.metadata);
    Ok(support::ScanDone {ahead: Default::default(), review_origin: Default::default(), library:None, reread_moves:None, member_listing:Some(Box::new(MemberListing { metadata:scan.metadata,scan_rows })),changed_sources:scan.changed_sources,stamps:Some(stamps),
        partial:false,pending_edges:(false,false),source_order,id:0,dir:(*node.path).clone(),shots,ratings,marks,start:0,
        land:None,land_by_photo:Some(support::Named::default()),extra,rotations:folder.rotations,attrs:folder.attrs,
        had_file:folder.had_file,from_ledger:folder.from_ledger,identity:folder.identity,manifest:folder.manifest,sort,
        front_page: false, scan_err:false, scan_denied:false,unlisted_target:None,review_load:folder.review_load,taken_pass:None,delete_asks:Some(folder.delete_asks)})
}

#[cfg(test)]
mod tests {
    use super::*;
    /// Falsifier: call review_data_state before the member's read. The ordinary conversion path
    /// renames the generated legacy file, which a passive Library read must leave byte-for-byte alone.
    #[test]
    fn the_real_member_listing_reads_legacy_review_without_migrating_or_losing_fields() {
        let dir=std::env::temp_dir().join(format!("falcon-member-{}-{}",std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&dir).unwrap();
        struct Temp(PathBuf);
        impl Drop for Temp {fn drop(&mut self) {
            let base=std::env::temp_dir().canonicalize().unwrap();
            if let Ok(path)=self.0.canonicalize() {if path.starts_with(base) {let _=std::fs::remove_dir_all(path);}}
        }}
        let _temp=Temp(dir.clone());
        let bytes=br#"{"photos":{"p000000":{"rating":4,"flag":true}},"rotations":{"p000000":3},"sort":"name.desc","resume_shot":"p000000","info_min":true}"#;
        std::fs::write(dir.join(support::LEGACY_SELECTION_FILE),bytes).unwrap();
        let original=super::super::tests::snapshot(vec![1]);
        let mut node=original.folders[&original.order.photos[0].folder].clone();node.path=Arc::new(dir.clone());
        let shots=node.record.shots(&dir);
        let input=crate::file_queue::ListingInput {review_on_return: None, library:Some(node),live:Arc::new(shots.clone()),live_sort:None,
            sort_lru:Vec::new(),sort_cap:10,inline_dates:false};
        let listed=crate::file_queue::run_listing(&dir,input,|_|Ok(falcon_decode::FolderScan {shots,metadata:Default::default(),
            appledouble:0,enumerate_ms:0,headers_ms:0,finish_ms:0,header_reads:0,readers:1,changed_sources:Default::default()}));
        let done=listed.result.unwrap();
        assert_eq!(done.ratings,vec![4]);assert_eq!(done.marks,vec![support::MARK_FLAG]);
        assert_eq!(done.rotations.get("p000000"),Some(&3));assert_eq!(done.attrs.resume_shot.as_deref(),Some("p000000"));
        assert_eq!(done.review_load,support::ReviewLoad::Loaded);
        assert!(dir.join(support::LEGACY_SELECTION_FILE).exists(),"a member read never renames the legacy file");
        assert!(!dir.join(support::SELECTION_FILE).exists());
        assert_eq!(std::fs::read(dir.join(support::LEGACY_SELECTION_FILE)).unwrap(),bytes);
    }
}
