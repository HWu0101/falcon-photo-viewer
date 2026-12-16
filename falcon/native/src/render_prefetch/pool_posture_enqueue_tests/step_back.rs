use super::*;

const HERE: usize = 100;

fn tick(rig: &Rig, shots: &[Shot], c: usize) -> Vec<usize> {
    let balanced = support::mode_limits(
        support::MODE_BALANCED, support::CustomLimits::BALANCED_COPY, Some(900.0),
        64, 30.0, None, None, None,
    );
    rig.tick_mode(c, shots, costly_view(), support::costly_prefetch_cap(64), false, balanced)
}

fn assert_bar_pace(queued: &[usize], c: usize) {
    assert_eq!(queued[0], c);
    let (ahead, behind): (Vec<_>, Vec<_>) = queued[1..=10].iter().copied().partition(|&i| i > c);
    assert_eq!(ahead, (c + 1..=c + 8).collect::<Vec<_>>());
    assert_eq!(behind, vec![c - 1, c - 2]);
}

/// "Behind first" is an order, not a block: the photo on screen, the photos behind nearest first,
/// then the photos ahead nearest first. Returns how many photos ahead followed.
fn assert_behind_then_ahead(queued: &[usize], c: usize, behind: &[usize]) -> usize {
    assert_eq!(queued[0], c, "{queued:?}");
    assert_eq!(queued[1..=behind.len()], *behind, "{queued:?}");
    let ahead = &queued[behind.len() + 1..];
    assert!(ahead.iter().copied().eq(c + 1..c + 1 + ahead.len()), "{queued:?}");
    ahead.len()
}

fn assert_behind_first(rig: &Rig, shots: &[Shot], c: usize) {
    let behind: Vec<_> = (c - 10..c).rev().collect();
    assert!(assert_behind_then_ahead(&tick(rig, shots, c), c, &behind) > 0);
}

#[test]
fn a_relative_step_back_queues_the_ten_behind_nearest_first_then_the_photos_ahead() {
    let rig = Rig::new();
    let shots: Vec<_> = (0..200).map(jpeg).collect();
    assert_bar_pace(&tick(&rig, &shots, HERE + 1), HERE + 1);
    rig.preview_priority.note_step(-1, "key", 8);
    assert_behind_first(&rig, &shots, HERE);
    assert_eq!(rig.meter_win.get(), (40, 10));
}

#[test]
fn filling_behind_resumes_bar_pace_until_another_step_back() {
    let rig = Rig::new();
    let shots: Vec<_> = (0..200).map(jpeg).collect();
    rig.preview_priority.note_step(-1, "key", 8);
    let entry = FastEntry {
        rendition: Default::default(),
        img: slint::Image::default(), w: 1, h: 1, blur: Arc::from([]), bw: 0, bh: 0,
        dim: 2048, turns: 0,
    };
    for i in HERE - 9..HERE {
        rig.fast.cache.borrow_mut().insert(i, entry.clone());
    }
    assert!(assert_behind_then_ahead(&tick(&rig, &shots, HERE), HERE, &[HERE - 10]) > 0);
    rig.fast.cache.borrow_mut().insert(HERE - 10, entry);
    let queued = tick(&rig, &shots, HERE);
    assert!(queued.len() > 1);
    assert!(queued.iter().copied().eq(HERE..HERE + queued.len()));
    rig.fast.cache.borrow_mut().clear();
    assert_bar_pace(&tick(&rig, &shots, HERE), HERE);
}

#[test]
fn filling_preparable_photos_behind_resumes_bar_pace_despite_gaps() {
    let rig = Rig::new();
    // Performance gives fast photos their full reach with a slow photo in the window.
    // The folder edges leave ten places behind and forty ahead.
    let here = 10;
    let mut shots: Vec<_> = (0..=here + 40).map(jpeg).collect();
    let slow = here - 4;
    let failed = here - 6;
    shots[slow] = heic(slow);
    rig.fast.failed.lock().unwrap().insert((1, failed));
    let tick = || rig.tick(here, &shots, costly_view(), support::costly_prefetch_cap(64), false);
    rig.preview_priority.note_step(-1, "key", 8);

    let behind: Vec<_> = (0..here).rev().filter(|&i| i != slow && i != failed).collect();
    let queued = tick();
    assert_eq!(rig.meter_win.get(), (40, 9));
    assert!(assert_behind_then_ahead(&queued, here, &behind) > 0);

    let entry = FastEntry {
        rendition: Default::default(),
        img: slint::Image::default(), w: 1, h: 1, blur: Arc::from([]), bw: 0, bh: 0,
        dim: 2048, turns: 0,
    };
    for &i in &behind[..behind.len() - 1] {
        rig.fast.cache.borrow_mut().insert(i, entry.clone());
    }
    assert!(assert_behind_then_ahead(&tick(), here, &[0]) > 0);

    rig.fast.cache.borrow_mut().insert(0, entry);
    assert_eq!(tick(), (here..=here + 40).collect::<Vec<_>>());
    rig.fast.cache.borrow_mut().clear();
    assert_bar_pace(&tick(), here);
}

#[test]
fn a_forward_step_restores_bar_pace() {
    let rig = Rig::new();
    let shots: Vec<_> = (0..200).map(jpeg).collect();
    rig.preview_priority.note_step(-1, "key", 8);
    assert_behind_first(&rig, &shots, HERE);
    rig.preview_priority.note_step(1, "key", 8);
    assert_bar_pace(&tick(&rig, &shots, HERE + 1), HERE + 1);
}

#[test]
fn an_earlier_jump_and_a_library_arrival_use_bar_pace() {
    let rig = Rig::new();
    let shots: Vec<_> = (0..200).map(jpeg).collect();
    rig.preview_priority.note_step(-1, "key", 8);
    assert_behind_first(&rig, &shots, HERE + 1);
    rig.preview_priority.resume_bar_pace("jump");
    assert_bar_pace(&tick(&rig, &shots, HERE), HERE);
    rig.preview_priority.note_step(-1, "key", 8);
    rig.preview_priority.resume_bar_pace("folder");
    assert_bar_pace(&tick(&rig, &shots, HERE - 1), HERE - 1);
}

#[test]
fn a_step_back_in_a_slow_folder_uses_the_three_behind() {
    let rig = Rig::new();
    let shots: Vec<_> = (0..200).map(heic).collect();
    rig.preview_priority.note_step(-1, "key", 8);
    let queued = tick(&rig, &shots, HERE);
    assert_eq!(rig.meter_win.get(), (8, 3));
    assert_behind_then_ahead(&queued, HERE, &[HERE - 1, HERE - 2, HERE - 3]);
}
