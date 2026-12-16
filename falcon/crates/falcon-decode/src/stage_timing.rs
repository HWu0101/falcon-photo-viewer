//! Wall time in the existing decode operations, collected only during a diagnostic job.
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub enum Part {
    Queue,
    Dispatch,
    Checks,
    HeaderOpen,
    HeaderRead,
    Open,
    Read,
    OpenRead,
    Decode,
    CodecIo,
    Rgba,
    Post,
    Handoff,
}

pub const PARTS: [(Part, &str); 13] = [
    (Part::Queue, "queue_wait"),
    (Part::Dispatch, "pop_to_start"),
    (Part::Checks, "checks"),
    (Part::HeaderOpen, "header_open"),
    (Part::HeaderRead, "header_read"),
    (Part::Open, "open"),
    (Part::Read, "read"),
    (Part::OpenRead, "open_read"),
    (Part::Decode, "decode"),
    (Part::CodecIo, "codec_io"),
    (Part::Rgba, "rgba"),
    (Part::Post, "post"),
    (Part::Handoff, "handoff"),
];

#[derive(Clone, Copy, Default)]
pub struct Sample {
    pub micros: [Option<u64>; PARTS.len()],
}

impl Sample {
    pub fn add(&mut self, part: Part, elapsed: Duration) {
        let value = self.micros[part as usize].get_or_insert(0);
        *value = value.saturating_add(elapsed.as_micros() as u64);
    }
}

type Gate = fn() -> Option<u64>;
thread_local! {
    static GATE: Cell<Option<(Gate, u64)>> = const { Cell::new(None) };
    static CURRENT: Cell<Option<(Part, Instant)>> = const { Cell::new(None) };
    static TOTAL: Cell<Sample> = const { Cell::new(Sample { micros: [None; PARTS.len()] }) };
}

pub struct Session {
    previous_gate: Option<(Gate, u64)>,
    previous_part: Option<(Part, Instant)>,
    previous_sample: Sample,
    // The session must stay on the thread which entered it.
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl Session {
    pub fn start(gate: Gate) -> Option<Self> {
        let ticket = gate()?;
        Some(Self {
            previous_gate: GATE.replace(Some((gate, ticket))),
            previous_part: CURRENT.take(),
            previous_sample: TOTAL.take(),
            _thread: std::marker::PhantomData,
        })
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        GATE.set(self.previous_gate);
        CURRENT.set(self.previous_part);
        TOTAL.set(self.previous_sample);
    }
}

pub fn active() -> bool {
    GATE.get().is_some_and(|(gate, ticket)| gate() == Some(ticket))
}

pub fn sample() -> Option<Sample> {
    active().then(|| TOTAL.get())
}

pub fn add(part: Part, elapsed: Duration) {
    if active() {
        let mut sample = TOTAL.get();
        sample.add(part, elapsed);
        TOTAL.set(sample);
    }
}

fn switch(to: Option<Part>) -> Option<Part> {
    let now = Instant::now();
    let prev = CURRENT.replace(to.map(|part| (part, now)));
    if let Some((part, since)) = prev {
        let mut sample = TOTAL.get();
        sample.add(part, now.saturating_duration_since(since));
        TOTAL.set(sample);
    }
    prev.map(|(part, _)| part)
}

/// Nested spans are exclusive: a header read inside the format check is charged only to reading.
pub struct Span {
    previous: Option<Part>,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

pub fn begin(part: Part) -> Option<Span> {
    // Metadata and frost preparation are measured together, including any metadata-file probes.
    (active() && !matches!(CURRENT.get(), Some((Part::Post, _))))
        .then(|| Span { previous: switch(Some(part)), _thread: std::marker::PhantomData })
}

impl Drop for Span {
    fn drop(&mut self) {
        if active() {
            switch(self.previous);
        } else {
            CURRENT.set(None);
        }
    }
}

#[inline]
pub fn during<T>(part: Part, work: impl FnOnce() -> T) -> T {
    let _span = begin(part);
    work()
}
