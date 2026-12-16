//! Write policy belongs to the installed Library list, not a pending opening request. Generic
//! review/rotation stores and captured, already-authorized jobs keep their multi-owner capability.
use crate::{identity::ShotIndex, library_open::WindowEvent};
use falcon_decode::Shot;
use std::{cell::RefCell, collections::HashSet, sync::Arc};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum WriteAction { Review, Rotation, History, Files, Xmp, Save, FolderSettings }
struct Installed { shots: Arc<Vec<Shot>>, index: Arc<ShotIndex>, owners: usize, seam: Option<usize> }
thread_local! { static INSTALLED: RefCell<Option<Installed>> = const { RefCell::new(None) }; }

/// Install beside list/index/review. Counting DISTINCT owners keeps a one-owner Each list editable.
pub(crate) fn install_context(library: bool, shots: Arc<Vec<Shot>>, index: Arc<ShotIndex>) {
    let next = library.then(|| {
        let owners = (0..index.len()).filter_map(|i|index.folder_at(i)).collect::<HashSet<_>>().len();
        Installed { shots, index, owners, seam: None }
    });
    INSTALLED.with(|s| *s.borrow_mut() = next);
}
/// The installed list holds each half's own stretch of a Compare further apart than one stretch: `at` is the place of
/// the second stretch's first photo (`OpenSession::accepted`, right after `install_context` in the same landing).
pub(crate) fn set_seam(at: Option<usize>) {
    INSTALLED.with(|s| if let Some(list) = s.borrow_mut().as_mut() { list.seam = at; });
}
/// Where the installed list's second stretch starts, when it holds two (`set_seam`); a step never crosses it
/// (`review_pin::next_photo`).
pub(crate) fn seam() -> Option<usize> { INSTALLED.with(|s| s.borrow().as_ref().and_then(|list| list.seam)) }
/// The places of the installed list the filmstrip and the grid show, the photo at `at` being on screen: the whole list,
/// or, when it holds the two halves' stretches of a Compare (`seam`), only the stretch of the half on screen, which
/// ends there as any stretch does; Tab to the other half shows the other's (the owner, 3 December 2026: "way 2 as
/// recommended for now").
pub(crate) fn shown_span(at: usize, len: usize) -> std::ops::Range<usize> {
    match seam().filter(|&s| s > 0 && s < len) {
        Some(s) if at < s => 0..s,
        Some(s) => s..len,
        None => 0..len,
    }
}
/// Only the installed Library list supplies tile identities.
pub(super) fn film_index() -> Option<Arc<ShotIndex>> {
    INSTALLED.with(|s| s.borrow().as_ref().map(|list| list.index.clone()))
}
pub(crate) fn library_installed() -> bool { INSTALLED.with(|s|s.borrow().is_some()) }
pub(super) fn multiple_owners() -> bool { blocked(|_|true) }
fn blocked(test: impl FnOnce(&Installed) -> bool) -> bool {
    INSTALLED.with(|s| s.borrow().as_ref().is_some_and(|installed| installed.owners > 1 && test(installed)))
}
fn held(action: WriteAction) -> bool {
    // Automatic persistence stays quiet. The interface owns the one-time wording for a person's act.
    if !matches!(action, WriteAction::Save) {
        if let Some(session) = super::landing::session() {
            session.borrow_mut().push_event(WindowEvent::WriteHeld { action });
        }
    }
    false
}
/// A person's act on the installed list. The sidecar switch is never held: over a list of several folders it asks its
/// catch-up over those folders (`xmp_catch_up.rs`; the owner, 7 December 2026: "if the user wants to sync, it syncs").
/// The automatic sidecar sync of the list stays held ([`permit_list`]): its record is keyed by name, one folder's.
pub(crate) fn permit(action: WriteAction) -> bool {
    if action == WriteAction::Xmp { return true; }
    if blocked(|_|true) || (action == WriteAction::Rotation && crate::library_persistence::photo_rotation_held()) {
        return held(action);
    }
    true
}
pub(crate) fn permit_index(index: &ShotIndex, action: WriteAction) -> bool {
    !blocked(|s|std::ptr::eq(s.index.as_ref(),index)) || held(action)
}
/// A captured ordinary list is not the newly installed Library list. Its authorized save may finish.
pub(crate) fn permit_list(shots: &[Shot], action: WriteAction) -> bool {
    !blocked(|s|s.shots.len() == shots.len() && s.shots.as_ptr() == shots.as_ptr()) || held(action)
}
pub(crate) fn recording_allowed() -> bool { !blocked(|_|true) }
/// Stage 5: the installed list spans several folders, so its stars, flags and rejects go through the Library's manager
/// (`library_marks.rs`) instead of being held. Asking says nothing (no held notice).
pub(crate) fn marks_through_library() -> bool { blocked(|_|true) }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::*;
    use crate::identity::{FolderIx, LiveList};
    struct Reset;
    impl Drop for Reset { fn drop(&mut self) { install_context(false,Arc::new(Vec::new()),Arc::new(ShotIndex::default())); } }
    fn shot(folder: &str, n: usize) -> Shot { Shot { id:n,name:format!("p{n}"),has_raw:false,has_jpg:true,raw:None,
        jpg:Some(PathBuf::from(folder).join(format!("p{n}.jpg"))),kind:SrcKind::Jpeg,cloud_placeholder:false,sniffed:None } }
    /// Falsifier: make permit_index/permit_list always allow. Actual commands mutate the review/
    /// history, or the panic writer runs. A one-owner Each list and an outgoing captured list stay valid.
    #[test]
    fn installed_multifolder_commands_and_saves_are_held_but_one_owner_is_editable() {
        let _reset = Reset;
        let root = std::env::temp_dir().join(format!("falcon-library-write-{}-{}",std::process::id(),std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
        std::fs::create_dir(&root).unwrap();
        struct Temp(PathBuf);
        impl Drop for Temp { fn drop(&mut self) {
            let base = std::env::temp_dir().canonicalize().unwrap();
            if let Ok(path) = self.0.canonicalize() { if path.starts_with(base) { let _=std::fs::remove_dir_all(path); } }
        } }
        let _temp = Temp(root.clone());
        std::fs::create_dir(root.join("A")).unwrap();std::fs::create_dir(root.join("B")).unwrap();
        let table = Rc::new(crate::folder_table::FolderTable::new());
        let a = table.keep_beside(&root.join("A").to_string_lossy()); let b = table.keep_beside(&root.join("B").to_string_lossy());
        let shots = Arc::new(vec![shot(&a.spelling,0),shot(&b.spelling,1)]);
        let owners = vec![a.folder,b.folder];
        let landing = table.land_list((&[],&ShotIndex::default()),&shots,&owners);
        table.prepare_window(&owners);table.open(&a);
        let _live = LiveList::new(shots.clone(),landing.index.clone());
        let store = Rc::new(crate::review_store::ReviewStore::new(table.clone()));
        store.install(landing.index.clone(),vec![1,2],vec![0,0]);
        let history = Rc::new(RefCell::new(UndoRedo::default()));
        let seq = Rc::new(Cell::new(7)); let gen = Rc::new(Cell::new(10));
        let commands = crate::review_store::ReviewCommands::new(store.clone(),history.clone(),seq.clone(),gen.clone());
        let id = landing.index.id_at(0).unwrap();
        support::push_undo(&history,6,id,0,0);
        let rot = RotState::in_table(true,table.clone());
        install_context(true,shots.clone(),landing.index.clone());
        assert!(commands.set_rating(id,5).is_none());
        assert!(commands.set_mark(id,&|_|support::MARK_FLAG).is_none());
        assert!(commands.bulk(&[id],&|_|crate::review_store::Review {rating:5,mark:1},"Rating").is_empty());
        assert!(commands.undo(&rot,&|_|panic!("held undo must not invalidate"),0).is_none());
        assert!(commands.redo(&rot,&|_|panic!("held redo must not invalidate"),0).is_none());
        assert_eq!((store.rating_at(0),store.marks_at(0),history.borrow().undo.len(),seq.get(),gen.get()),(1,0,1,7,10));
        let saved = support::save_row(support::SaveReason::Rescue,&support::RowView {row:&a,shots:&shots,
            folders:landing.index.folders(),ratings:&store.ratings(),marks:&store.marks(),xmp_sync:false},|_,_| panic!("a held Library save must never enter the writer"));
        assert_eq!(saved,support::RowSaved::Held);
        let files = RefCell::new(support::FileHistory::default());
        let press = crate::file_queue::TakeOut {dir:a.spelling.clone(),gen:1,name:shots[0].name.clone(),photos:0,
            targets:vec![(0,shots[0].clone())],route:support::DeleteRoute::Bin {asks:false}};
        assert!(crate::file_queue::press_delete(&files,&history,8,press,&landing.index,Vec::new()).is_none());
        assert_eq!(files.borrow().newest_press,0,"a held file press does not touch history");
        let journal = RefCell::new(std::collections::HashMap::new());
        support::sync_xmp_ratings(true,&shots,&[1,2],&journal);
        assert!(journal.borrow().is_empty(),"a held XMP sync never prepares writes");
        assert_eq!(support::xmp_backfill(&shots,&[1,2],&journal),(0,0));
        assert!(!recording_allowed());
        for action in [WriteAction::Review,WriteAction::Rotation,WriteAction::History,WriteAction::Files,
            WriteAction::Save,WriteAction::FolderSettings] {
            assert!(!permit(action),"every installed multi-owner mutation category is held");
        }
        assert!(permit(WriteAction::Xmp),"the sidecar switch is never held: it asks its catch-up over the list's folders");
        let captured = vec![shot("outgoing",0)];
        assert!(permit_list(&captured,WriteAction::Save),"an outgoing ordinary job retains its authorization");
        // One DISTINCT owner, still represented by Each, remains an ordinary editable folder.
        let same = Arc::new(vec![shot(&a.spelling,0),shot(&a.spelling,1)]);
        let index = Arc::new(ShotIndex::first(2).owned_each(vec![a.folder,a.folder]));
        let _live = LiveList::new(same.clone(),index.clone());
        store.install(index.clone(),vec![1,2],vec![0,0]);
        install_context(true,same.clone(),index.clone());
        assert!(commands.set_rating(index.id_at(0).unwrap(),5).is_some_and(|e|e.changed));
        assert_eq!(store.rating_at(0),5);
        let calls = Cell::new(0);
        assert_eq!(support::save_row(support::SaveReason::Rescue,&support::RowView {row:&a,shots:&same,
            folders:index.folders(),ratings:&store.ratings(),marks:&store.marks(),xmp_sync:false},|_,_|{calls.set(calls.get()+1);Ok(())}),support::RowSaved::Written);
        assert_eq!(calls.get(),1);
        // The generic multi-owner store stays capable for later Library marking.
        let other = Arc::new(ShotIndex::first(2).owned_each(vec![FolderIx::of("C"),FolderIx::of("D")]));
        install_context(true,shots,landing.index);
        store.install(other.clone(),vec![0,0],vec![0,0]);
        assert!(commands.set_rating(other.id_at(0).unwrap(),3).is_some_and(|e|e.changed));
    }
}
