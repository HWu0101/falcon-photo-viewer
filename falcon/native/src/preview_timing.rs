//! Diagnostic-only worker batches and benchmark stage totals. A job's spans belong to its own thread.
use crate::support;
use falcon_decode::stage_timing::{self as timing, Part, Sample, Session, PARTS};
use std::{
    collections::BTreeMap,
    fmt::Write,
    sync::{LazyLock, Mutex},
    time::Instant,
};

pub(crate) type Stamp = (u64, Instant);
pub(crate) type Dequeued = (Stamp, Option<Instant>);

pub(crate) fn stamp() -> Option<Stamp> {
    support::diagnostic_ticket().map(|ticket| (ticket, Instant::now()))
}

pub(crate) fn at_worker<T>(popped: Option<Dequeued>, work: impl FnOnce() -> T) -> T {
    let _scope = popped.and_then(|((ticket, since), admitted)| {
        if support::diagnostic_ticket() != Some(ticket) {
            return None;
        }
        let session = Session::start(support::diagnostic_ticket)?;
        timing::add(Part::Dispatch, since.elapsed());
        if let Some(admitted) = admitted {
            timing::add(Part::Queue, since.saturating_duration_since(admitted));
        }
        Some(session)
    });
    work()
}

const BATCH: usize = 32;
type Buckets = BTreeMap<(bool, &'static str), Vec<Sample>>;
static WORKERS: LazyLock<Mutex<(u64, Buckets)>> =
    LazyLock::new(|| Mutex::new((0, BTreeMap::new())));

pub(crate) fn worker_sent(super_tier: bool, format: &'static str) {
    let Some(sample) = timing::sample() else { return };
    let Some(ticket) = support::diagnostic_ticket() else { return };
    let batch = {
        let mut windows = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
        if windows.0 != ticket {
            windows.1.clear();
            windows.0 = ticket;
        }
        let samples = windows.1.entry((super_tier, format)).or_default();
        samples.push(sample);
        if samples.len() < BATCH {
            return;
        }
        std::mem::take(samples)
    };
    if support::diagnostic_ticket() == Some(ticket) {
        support::log_event(&worker_line(super_tier, format, &batch));
    }
}

pub(crate) fn flush_workers() {
    let Some(ticket) = support::diagnostic_ticket() else { return };
    let batches: Vec<_> = {
        let mut windows = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
        if windows.0 != ticket {
            return;
        }
        windows
            .1
            .iter_mut()
            .filter(|(_, batch)| batch.len() >= 2)
            .map(|(&key, batch)| (key, std::mem::take(batch)))
            .collect()
    };
    for ((super_tier, format), batch) in batches {
        if support::diagnostic_ticket() != Some(ticket) {
            break;
        }
        support::log_event(&worker_line(super_tier, format, &batch));
    }
}

fn worker_line(super_tier: bool, format: &str, samples: &[Sample]) -> String {
    let tier = if super_tier { "super" } else { "sub" };
    let mut line = format!("decode-stages fast {tier} {format} n={} median/max_us", samples.len());
    for (part, name) in PARTS {
        let mut values: Vec<u64> = samples.iter().filter_map(|s| s.micros[part as usize]).collect();
        values.sort_unstable();
        let _ = write!(line, " {name}=");
        if let Some(max) = values.last() {
            let _ = write!(line, "{}/{}", values[values.len() / 2], max);
        } else {
            line.push('-');
        }
    }
    line
}

#[derive(Default)]
struct Run {
    totals: Sample,
    active: usize,
    peak: usize,
    before: Option<u64>,
}

pub(crate) struct Bench(Option<(u64, Mutex<Run>)>);

impl Bench {
    pub(crate) fn new(timed: bool) -> Self {
        Self(
            timed
                .then(support::diagnostic_ticket)
                .flatten()
                .map(|ticket| (ticket, Mutex::new(Run::default()))),
        )
    }

    pub(crate) fn job<T>(&self, work: impl FnOnce() -> T) -> T {
        let Some((ticket, run)) = &self.0 else { return work() };
        if support::diagnostic_ticket() != Some(*ticket) {
            return work();
        }
        let Some(_scope) = Session::start(support::diagnostic_ticket) else { return work() };
        let out = work();
        if let Some(sample) = timing::sample() {
            let mut r = run.lock().unwrap_or_else(|e| e.into_inner());
            for (dest, value) in r.totals.micros.iter_mut().zip(sample.micros) {
                if let Some(value) = value {
                    *dest.get_or_insert(0) += value;
                }
            }
        }
        out
    }

    /// Only the call to decode counts as in flight; a post-decode blur cannot inflate the peak.
    pub(crate) fn decoding<T>(&self, work: impl FnOnce() -> T) -> T {
        let Some((ticket, run)) = &self.0 else { return work() };
        if support::diagnostic_ticket() != Some(*ticket) || !timing::active() {
            return work();
        }
        {
            let mut r = run.lock().unwrap_or_else(|e| e.into_inner());
            r.active += 1;
            r.peak = r.peak.max(r.active);
        }
        struct Leave<'a>(&'a Mutex<Run>);
        impl Drop for Leave<'_> {
            fn drop(&mut self) {
                self.0.lock().unwrap_or_else(|e| e.into_inner()).active -= 1;
            }
        }
        let _leave = Leave(run);
        work()
    }

    /// Windows loads nvJPEG's compressed input before its codec warmup and stopwatch.
    #[cfg(not(target_os = "macos"))]
    pub(crate) fn before_timer<T>(&self, work: impl FnOnce() -> T) -> T {
        let Some((ticket, run)) = &self.0 else { return work() };
        let Some((at, start)) = stamp() else { return work() };
        if at != *ticket {
            return work();
        }
        let out = work();
        if support::diagnostic_ticket() == Some(*ticket) {
            run.lock().unwrap_or_else(|e| e.into_inner()).before =
                Some(start.elapsed().as_micros() as u64);
        }
        out
    }

    pub(crate) fn report(&self, tier: &str, engine: &str, ok: usize) {
        let Some((ticket, run)) = &self.0 else { return };
        if support::diagnostic_ticket() == Some(*ticket) {
            let r = run.lock().unwrap_or_else(|e| e.into_inner());
            let line = bench_line(tier, engine, ok, &r);
            drop(r);
            support::log_event(&line);
        }
    }
}

fn bench_line(tier: &str, engine: &str, ok: usize, run: &Run) -> String {
    let mut line =
        format!("benchmark decode-stages {tier} {engine} ok={ok} peak={} sum_us", run.peak);
    for (part, name) in PARTS {
        let _ = write!(line, " {name}=");
        if let Some(value) = run.totals.micros[part as usize] {
            let _ = write!(line, "{value}");
        } else {
            line.push('-');
        }
    }
    line.push_str(" source_before_timer=");
    if let Some(us) = run.before {
        let _ = write!(line, "{us}");
    } else {
        line.push('-');
    }
    line
}

pub(crate) struct QueueTimes {
    ticket: u64,
    // Unknown for entries which were already queued when diagnostics were enabled.
    entries: std::collections::HashMap<usize, (Option<Instant>, bool)>,
}

impl QueueTimes {
    pub(crate) fn take(pump: &mut support::Pump) -> Option<Self> {
        let old = pump.times.take();
        let ticket = support::diagnostic_ticket()?;
        Some(old.filter(|q| q.ticket == ticket).unwrap_or_else(|| Self {
            ticket,
            entries: pump.queue.iter().map(|&i| (i, (None, false))).collect(),
        }))
    }

    pub(crate) fn rebuilt(&mut self, queue: &std::collections::VecDeque<usize>) {
        if support::diagnostic_ticket() != Some(self.ticket) {
            return;
        }
        let now = Instant::now();
        for (_, kept) in self.entries.values_mut() {
            *kept = false;
        }
        for &id in queue {
            self.entries.entry(id).or_insert((Some(now), false)).1 = true;
        }
        self.entries.retain(|_, (_, kept)| *kept);
    }

    pub(crate) fn front(&mut self, id: usize) {
        if support::diagnostic_ticket() == Some(self.ticket) {
            self.entries.entry(id).or_insert_with(|| (Some(Instant::now()), true));
        }
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(usize) -> bool) {
        self.entries.retain(|id, _| keep(*id));
    }
}

pub(crate) fn dequeued(pump: &mut support::Pump, id: usize) -> Option<Dequeued> {
    let popped = stamp()?;
    let first = pump
        .times
        .as_mut()
        .filter(|q| q.ticket == popped.0)
        .and_then(|q| q.entries.remove(&id))
        .and_then(|(at, _)| at);
    Some((popped, first))
}

