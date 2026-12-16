//! Falcon patch: thread-scoped glass preparation measurements; no clocks outside a scope.
use alloc::string::String;
use std::{cell::RefCell, time::{Duration, Instant}};

/// A packaging probe observes successful compiler calls on every device and thread.
/// The first argument identifies the device within this process.
pub type StageObserver = fn(usize, &str, &str, &str, &str, Duration);
static OBSERVER: std::sync::OnceLock<StageObserver> = std::sync::OnceLock::new();

pub fn observe_stages(observer: StageObserver) {
    let _ = OBSERVER.set(observer);
}

pub(super) fn stage_observer() -> Option<StageObserver> {
    OBSERVER.get().copied()
}

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub compiler: Option<String>,
    pub stages: u32,
    pub shipped: u32,
    pub cache_hits: u32,
    pub psos: u32,
    pub translate: Duration,
    pub compile: Duration,
    pub pso: Duration,
}
thread_local! { static STATE: RefCell<Option<Stats>> = const { RefCell::new(None) }; }
/// A scope belongs to the calling thread and excludes other devices' worker activity.
pub struct Scope { _thread: core::marker::PhantomData<std::rc::Rc<()>> }
impl Scope {
    pub fn begin() -> Self {
        STATE.with_borrow_mut(|s| { assert!(s.is_none(), "nested startup trace"); *s = Some(Stats::default()); });
        Self { _thread: core::marker::PhantomData }
    }
    pub fn finish(self) -> Stats {
        STATE.with_borrow_mut(|s| s.take().unwrap_or_default())
    }
}
impl Drop for Scope {
    fn drop(&mut self) { let _ = STATE.try_with(|s| { s.borrow_mut().take(); }); }
}
#[derive(Clone, Copy)]
pub(super) enum Part { Translate, Compile, Pso }
pub(super) struct Timer { start: Option<Instant>, part: Part, success: bool }
impl Timer {
    pub(super) fn start(part: Part) -> Self {
        Self { start: STATE.with_borrow(|s| s.as_ref().map(|_| Instant::now())), part, success: false }
    }
    pub(super) fn success(&mut self) { self.success = true; }
}
impl Drop for Timer {
    fn drop(&mut self) {
        let Some(start) = self.start else { return };
        let elapsed = start.elapsed();
        STATE.with_borrow_mut(|s| if let Some(s) = s {
            match self.part {
                Part::Translate => s.translate += elapsed,
                Part::Compile => { s.compile += elapsed; s.stages += u32::from(self.success); }
                Part::Pso => { s.pso += elapsed; s.psos += u32::from(self.success); }
            }
        });
    }
}
pub(super) fn compiler(name: impl FnOnce() -> String) {
    STATE.with_borrow_mut(|s| if let Some(s) = s { s.compiler.get_or_insert_with(name); });
}
pub(super) fn cache_hit() {
    STATE.with_borrow_mut(|s| if let Some(s) = s { s.cache_hits += 1; });
}

pub(super) fn shipped_hit() {
    STATE.with_borrow_mut(|s| if let Some(s) = s { s.stages += 1; s.shipped += 1; });
}
