//! Fixed-memory scroll episode arithmetic. All times are monotonic milliseconds.
use std::fmt::Write;

pub const LOCATIONS: usize = 5;
pub const NAMES: [&str; LOCATIONS] = ["Settings", "grid", "Events", "filmstrip", "Review"];
pub type Positions = [Option<f32>; LOCATIONS];
pub const QUIET_MS: u64 = 300;
pub const STILL_MS: u64 = 50;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Phase {
    Started,
    #[default]
    Moved,
    Ended,
    Cancelled,
}
impl Phase {
    fn index(self) -> usize {
        match self {
            Self::Started => 0,
            Self::Moved => 1,
            Self::Ended => 2,
            Self::Cancelled => 3,
        }
    }
    fn name(self) -> &'static str {
        match self {
            Self::Started => "started",
            Self::Moved => "moved",
            Self::Ended => "ended",
            Self::Cancelled => "cancelled",
        }
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Message {
    pub at: u64,
    pub raw: i16,
    pub horizontal: bool,
    pub phase: Phase,
}
impl Message {
    pub fn whole(self) -> bool {
        self.raw % 120 == 0
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Position {
    pub at: u64,
    pub px: f32,
}

#[derive(Clone, Debug)]
pub struct Ring<T: Copy + Default, const N: usize> {
    items: [T; N],
    next: usize,
    len: usize,
}
impl<T: Copy + Default, const N: usize> Default for Ring<T, N> {
    fn default() -> Self {
        Self {
            items: [T::default(); N],
            next: 0,
            len: 0,
        }
    }
}
impl<T: Copy + Default, const N: usize> Ring<T, N> {
    fn push(&mut self, value: T) {
        self.items[self.next] = value;
        self.next = (self.next + 1) % N;
        self.len = (self.len + 1).min(N);
    }
    fn iter(&self) -> impl Iterator<Item = &T> {
        (0..self.len).map(|i| &self.items[(self.next + N - self.len + i) % N])
    }
}

#[derive(Clone, Debug, Default)]
pub struct Motion {
    pub tail: Ring<Position, 60>,
    last: Option<f32>,
    direction: f32,
    min: f32,
    max: f32,
    back: [(f32, u64); 2],
    pub distance: f32,
    pub net: f32,
    pub after_distance: f32,
    pub after_net: f32,
    pub after_ms: u64,
    pub bounce: f32,
    pub bounce_at: u64,
}
impl Motion {
    fn sample(&mut self, at: u64, px: Option<f32>, last_input: u64) -> bool {
        let Some(px) = px.filter(|v| v.is_finite()) else {
            self.last = None;
            return false;
        };
        self.tail.push(Position { at, px });
        let Some(last) = self.last.replace(px) else {
            self.min = px;
            self.max = px;
            return false;
        };
        let delta = px - last;
        if delta == 0.0 {
            return false;
        }
        self.distance += delta.abs();
        self.net += delta;
        self.after_distance += delta.abs();
        self.after_net += delta;
        self.after_ms = at.saturating_sub(last_input);
        if self.direction == 0.0 {
            self.direction = delta.signum();
        }
        self.min = self.min.min(px);
        self.max = self.max.max(px);
        for (i, back) in [px - self.min, self.max - px].into_iter().enumerate() {
            if back > self.back[i].0 {
                self.back[i] = (back, at);
            }
        }
        let direction = if self.net == 0.0 {
            self.direction
        } else {
            self.net.signum()
        };
        (self.bounce, self.bounce_at) = self.back[usize::from(direction > 0.0)];
        true
    }
    fn message(&mut self) {
        self.after_distance = 0.0;
        self.after_net = 0.0;
        self.after_ms = 0;
    }
}

#[derive(Clone, Debug, Default)]
pub struct Axis {
    pub count: u64,
    pub sum: i64,
    pub largest: i32,
    direction: i16,
    pub opposite_count: u64,
    pub opposite_sum: i64,
    pub last_forward: u64,
    pub first_opposite: Option<u64>,
    pub last_opposite: Option<u64>,
    signs: [(u64, i64, Option<u64>, Option<u64>); 2],
}
impl Axis {
    fn message(&mut self, raw: i16, at: u64) {
        self.count += 1;
        self.sum += i64::from(raw);
        self.largest = self.largest.max(i32::from(raw).abs());
        if self.direction == 0 {
            self.direction = raw.signum();
        }
        if raw != 0 {
            let sign = &mut self.signs[usize::from(raw > 0)];
            sign.0 += 1;
            sign.1 += i64::from(raw);
            sign.2.get_or_insert(at);
            sign.3 = Some(at);
        }
        let forward = usize::from(if self.sum == 0 {
            self.direction > 0
        } else {
            self.sum > 0
        });
        let (count, sum, first, last) = self.signs[1 - forward];
        self.opposite_count = count;
        self.opposite_sum = sum;
        self.first_opposite = first;
        self.last_opposite = last;
        self.last_forward = self.signs[forward].3.unwrap_or(0);
    }
}

#[derive(Clone, Debug)]
pub struct Episode {
    pub start: u64,
    pub last_input: u64,
    pub last_motion: u64,
    pub count: u64,
    pub fractional: u64,
    pub phases: [u64; 4],
    pub axes: [Axis; 2],
    pub raw: Ring<Message, 40>,
    pub motion: [Motion; LOCATIONS],
    pub still_why: [[u32; 8]; LOCATIONS],
    pub still_coalesced: [u64; LOCATIONS],
}
impl Episode {
    pub fn new(at: u64, positions: Positions) -> Self {
        let mut e = Self {
            start: at,
            last_input: at,
            last_motion: at,
            count: 0,
            fractional: 0,
            phases: [0; 4],
            axes: Default::default(),
            raw: Default::default(),
            motion: Default::default(),
            still_why: Default::default(),
            still_coalesced: Default::default(),
        };
        e.sample(at, positions);
        e
    }
    pub fn sample(&mut self, now: u64, positions: Positions) {
        for (m, p) in self.motion.iter_mut().zip(positions) {
            if m.sample(
                now.saturating_sub(self.start),
                p,
                self.last_input - self.start,
            ) {
                self.last_motion = now;
            }
        }
    }
    pub fn ready(&self, now: u64) -> bool {
        now.saturating_sub(self.last_input) >= QUIET_MS
            && now.saturating_sub(self.last_motion) >= STILL_MS
    }
    pub fn message(&mut self, mut m: Message) {
        self.last_input = m.at;
        m.at = m.at.saturating_sub(self.start);
        self.count += 1;
        self.fractional += u64::from(!m.whole());
        self.phases[m.phase.index()] += 1;
        self.axes[usize::from(m.horizontal)].message(m.raw, m.at);
        self.raw.push(m);
        for motion in &mut self.motion {
            motion.message();
        }
    }
    /// Formatting happens once per closed episode, outside message accumulation.
    pub fn line(&self) -> String {
        let mut s = format!("scroll: messages={} span_ms={} kind={} fractional={} phases(started,moved,ended,cancelled)={:?}", self.count, self.last_input-self.start, if self.fractional > 0 { "touchpad-like" } else { "wheel-like" }, self.fractional, self.phases);
        for (name, axis) in ["y", "x"].into_iter().zip(&self.axes) {
            if axis.count == 0 {
                continue;
            }
            let relative = |at: Option<u64>| {
                at.map(|t| (t as i128 - axis.last_forward as i128).to_string())
                    .unwrap_or_else(|| "-".into())
            };
            let _ = write!(s, " {name}(n,sum_raw,max_raw,opposite_n,opposite_raw,opposite_first_ms,opposite_last_ms)={},{},{},{},{},{},{}", axis.count, axis.sum, axis.largest, axis.opposite_count, axis.opposite_sum, relative(axis.first_opposite), relative(axis.last_opposite));
        }
        let _ = write!(s, " where=");
        let mut any = false;
        for (name, m) in NAMES.into_iter().zip(&self.motion) {
            if m.distance == 0.0 {
                continue;
            }
            if any {
                s.push('|');
            }
            any = true;
            let _ = write!(s, "{name}(net_px,path_px,after_ms,after_net_px,after_path_px,bounce_px,bounce_ms)={:.3},{:.3},{},{:.3},{:.3},{:.3},{}", m.net, m.distance, m.after_ms, m.after_net, m.after_distance, m.bounce, m.bounce_at);
        }
        if !any {
            s.push_str("unresolved");
        }
        s.push_str(" raw_tail=[");
        for (i, m) in self.raw.iter().enumerate() {
            if i != 0 {
                s.push(',');
            }
            let _ = write!(
                s,
                "{}:{}:{}:{}:{}",
                m.at,
                m.raw,
                if m.horizontal { "x" } else { "y" },
                if m.whole() { "whole" } else { "fractional" },
                m.phase.name()
            );
        }
        s.push(']');
        for (name, m) in NAMES.into_iter().zip(&self.motion) {
            if m.tail.len == 0 {
                continue;
            }
            let _ = write!(s, " {name}_positions=[");
            for (i, p) in m.tail.iter().enumerate() {
                if i != 0 {
                    s.push(',');
                }
                let _ = write!(s, "{}:{:.3}", p.at, p.px);
            }
            s.push(']');
        }
        for (i, name) in NAMES.into_iter().enumerate() {
            if self.still_why[i].iter().any(|n| *n != 0) {
                let _ = write!(s, " {name}_still_redraw_why=");
                for (j, cause) in i_slint_renderer_femtovg::frame_trace::NAMES.into_iter().enumerate() {
                    if j != 0 { s.push(','); }
                    let _ = write!(s, "{cause}:{}", self.still_why[i][j]);
                }
                let _ = write!(s, " {name}_still_coalesced_requests={}", self.still_coalesced[i]);
            }
        }
        s
    }
}

#[derive(Default)]
pub struct Trace {
    pub episode: Option<Episode>,
}
impl Trace {
    pub fn reset(&mut self) {
        self.episode = None;
    }
    /// Check the old episode BEFORE ingesting a new message, including when its idle timer was delayed.
    pub fn message(&mut self, m: Message, positions: Positions) -> Option<Episode> {
        let closed = self.finish_if_ready(m.at);
        let e = self
            .episode
            .get_or_insert_with(|| Episode::new(m.at, positions));
        e.message(m);
        closed
    }
    pub fn frame_with_cause(&mut self, now: u64, positions: Positions, cause: usize, coalesced: u32) {
        if let Some(e) = &mut self.episode {
            for (i, pos) in positions.iter().enumerate() {
                if pos.is_some() && *pos == e.motion[i].last {
                    e.still_why[i][cause] += 1;
                    e.still_coalesced[i] += u64::from(coalesced);
                }
            }
            e.sample(now, positions);
        }
    }
    pub fn finish_if_ready(&mut self, now: u64) -> Option<Episode> {
        if self.episode.as_ref().is_some_and(|e| e.ready(now)) {
            self.episode.take()
        } else {
            None
        }
    }
}

