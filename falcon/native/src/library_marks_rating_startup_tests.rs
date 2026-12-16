use super::*;

#[cfg(windows)]
#[test]
fn handoff58_a2_detached_volume_keeps_journal_until_a_later_start() {
    // Read the assigned-letter mask without touching any other drive.
    let drives = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
    assert_ne!(drives, 0);
    let unused = (0..26).rev().find(|bit| drives & (1 << bit) == 0).unwrap();
    let absent = PathBuf::from(format!("{}:\\", char::from(b'A' + unused)))
        .join(std::process::id().to_string());
    let tree = Tree::new(&[0]);
    let journals = tree.root.join("journals");
    fs::create_dir(&journals).unwrap();
    let kept = journals.join("0.pending");
    let gone = journals.join("1.pending");
    for (file, dir) in [(&kept, absent.as_path()), (&gone, tree.dir(0))] {
        fs::write(file, serde_json::to_vec(&serde_json::json!({
            "dir": dir, "changes": {},
        })).unwrap()).unwrap();
    }
    fs::remove_dir(tree.dir(0)).unwrap();
    let mut writer = crate::library_ratings::Writer::default();
    writer.recover(&journals, true);
    assert!(kept.is_file());
    assert!(!gone.exists());
    assert!(writer.all_ready().is_empty());
    assert!(!crate::library_ratings::outstanding().iter().any(|(dir, _)| dir == &absent));
    writer.recover(&journals, false);
    assert!(!kept.exists());
}

#[test]
fn handoff58_a1_startup_with_sync_off_drops_previous_session_journals() {
    let tree = Tree::new(&[1]);
    let dir = tree.dir(0);
    let shot = tree.folders[&0].record.shot(dir, 0);
    let member = shot.jpg.unwrap();
    fs::write(&member, []).unwrap();
    let root = tree.root.join("journal");
    fs::create_dir(&root).unwrap();
    let review = serde_json::json!({ "photos": { (shot.name.clone()): { "rating": 3 } } });
    fs::write(
        support::review_write_target(dir),
        serde_json::to_vec(&review).unwrap(),
    )
    .unwrap();
    let journal = serde_json::json!({ "dir": dir, "changes": { (shot.name): {
        "stars": 3, "raw": null, "finished": member.file_name().unwrap().to_str().unwrap()
    } } });
    fs::write(
        root.join("0.pending"),
        serde_json::to_vec(&journal).unwrap(),
    )
    .unwrap();
    let mut written = 0;
    run([support::startup_ratings(root.clone(), false)], |_, _| {
        written += 1;
        Ok(())
    });
    assert_eq!(written, 0);
    assert_eq!(fs::read_dir(root).unwrap().count(), 0);
}
