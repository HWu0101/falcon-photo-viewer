//! Timing the glass: GPU timestamps around every pass where the device has
//! `wgpu::Features::TIMESTAMP_QUERY`, otherwise the wall clock around submit + wait, less the median of
//! an empty submit + wait.
//!
//! Every update is submitted and waited for before the next, so no two updates overlap and the clock
//! of one update measures only that update. `GlassParams::repeat` draws the passes N times per update.
//! That stands in for a weaker card, with known weaknesses: a large GPU cache keeps the repeats' reads
//! in cache (understates memory cost), the fixed cost per pass is multiplied too (overstates), and only
//! the glass is scaled, not the photo draw around it.

use super::{GlassParams, GlassRenderer, GlassShape, GlassSource};
use anyhow::{bail, Context, Result};
use std::time::Instant;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Clock {
    /// GPU timestamps written at the start and end of each pass.
    GpuTimestamps,
    /// Wall clock around submit + `poll(Wait)`, less the empty-submit baseline.
    WallClock,
}

impl Clock {
    pub fn name(self) -> &'static str {
        match self {
            Clock::GpuTimestamps => "gpu-timestamps",
            Clock::WallClock => "wall-clock",
        }
    }
}

/// One update's time, ms.
#[derive(Clone, Copy, Debug)]
pub struct UpdateTime {
    /// From the start of its first pass to the end of its last (timestamps), or the wall time less the
    /// baseline.
    pub total_ms: f64,
    /// The sum of the prepasses' own durations (timestamps only).
    pub prepass_ms: Option<f64>,
    /// The sum of the glass passes' own durations (timestamps only).
    pub glass_ms: Option<f64>,
}

#[derive(Clone, Debug)]
pub struct Timing {
    pub clock: Clock,
    pub updates: Vec<UpdateTime>,
    /// The empty submit + wait median subtracted from each wall-clock update, ms.
    pub baseline_ms: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub p50: f64,
    pub p95: f64,
    pub max: f64,
}

/// Median, 95th percentile (nearest rank) and maximum. Empty input gives NaNs.
pub fn stats(v: &[f64]) -> Stats {
    if v.is_empty() {
        return Stats { p50: f64::NAN, p95: f64::NAN, max: f64::NAN };
    }
    let mut s = v.to_vec();
    s.sort_by(|a, b| a.total_cmp(b));
    let rank = |q: f64| s[((q * s.len() as f64).ceil() as usize).clamp(1, s.len()) - 1];
    Stats { p50: rank(0.5), p95: rank(0.95), max: s[s.len() - 1] }
}

fn wait(device: &wgpu::Device) -> Result<()> {
    device.poll(wgpu::PollType::wait_indefinitely()).map(|_| ()).context("device poll")
}

/// Times `count` updates after `warmup` untimed ones. `force_wall` uses the wall clock even where
/// timestamps exist (to exercise the fallback).
pub fn time_updates(
    r: &mut GlassRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    src: &GlassSource,
    shapes: &[GlassShape],
    p: &GlassParams,
    warmup: usize,
    count: usize,
    force_wall: bool,
) -> Result<Timing> {
    if count == 0 {
        bail!("nothing to time");
    }
    for _ in 0..warmup {
        r.render(queue, src, shapes, p)?;
        wait(device)?;
    }
    let use_ts = !force_wall && device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
    if use_ts {
        time_with_timestamps(r, device, queue, src, shapes, p, count)
    } else {
        time_with_wall_clock(r, device, queue, src, shapes, p, count)
    }
}

fn time_with_timestamps(
    r: &mut GlassRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    src: &GlassSource,
    shapes: &[GlassShape],
    p: &GlassParams,
    count: usize,
) -> Result<Timing> {
    let passes = p.passes();
    let n = 2 * passes * p.repeat;
    if n > wgpu::QUERY_SET_MAX_QUERIES {
        bail!("{n} timestamps per update exceed wgpu's {}", wgpu::QUERY_SET_MAX_QUERIES);
    }
    let set = device.create_query_set(&wgpu::QuerySetDescriptor {
        label: Some("falcon-glass-timestamps"),
        ty: wgpu::QueryType::Timestamp,
        count: n,
    });
    let bytes = n as u64 * 8;
    let resolve = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("falcon-glass-ts-resolve"),
        size: bytes,
        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let read = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("falcon-glass-ts-read"),
        size: bytes,
        usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let period_ns = queue.get_timestamp_period() as f64;
    let mut updates = Vec::with_capacity(count);
    for _ in 0..count {
        let mut enc = crate::submits::encoder(device, &wgpu::CommandEncoderDescriptor { label: Some("falcon-glass-timed") });
        r.encode(queue, &mut enc, src, shapes, p, Some(&set))?;
        enc.resolve_query_set(&set, 0..n, &resolve, 0);
        enc.copy_buffer_to_buffer(&resolve, 0, &read, 0, bytes);
        queue.submit([enc.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        read.slice(..).map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        wait(device)?;
        rx.recv().context("timestamp map channel")?.context("timestamp map")?;
        let ticks: Vec<u64> = {
            let view = read.slice(..).get_mapped_range();
            bytemuck::cast_slice::<u8, u64>(&view).to_vec()
        };
        read.unmap();
        let ms = |a: u64, b: u64| b.wrapping_sub(a) as f64 * period_ns / 1e6;
        let (mut pre, mut glass) = (0.0, 0.0);
        for k in 0..(passes * p.repeat) as usize {
            let d = ms(ticks[2 * k], ticks[2 * k + 1]);
            if k % passes as usize == passes as usize - 1 {
                glass += d;
            } else {
                pre += d;
            }
        }
        updates.push(UpdateTime {
            total_ms: ms(ticks[0], ticks[n as usize - 1]),
            prepass_ms: Some(pre),
            glass_ms: Some(glass),
        });
    }
    Ok(Timing { clock: Clock::GpuTimestamps, updates, baseline_ms: None })
}

fn time_with_wall_clock(
    r: &mut GlassRenderer,
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    src: &GlassSource,
    shapes: &[GlassShape],
    p: &GlassParams,
    count: usize,
) -> Result<Timing> {
    let mut empty = Vec::with_capacity(count);
    for _ in 0..count {
        let t0 = Instant::now();
        let enc = crate::submits::encoder(device, &wgpu::CommandEncoderDescriptor { label: Some("falcon-glass-empty") });
        queue.submit([enc.finish()]);
        wait(device)?;
        empty.push(t0.elapsed().as_secs_f64() * 1e3);
    }
    let baseline = stats(&empty).p50;
    let mut updates = Vec::with_capacity(count);
    for _ in 0..count {
        let t0 = Instant::now();
        r.render(queue, src, shapes, p)?;
        wait(device)?;
        let t = t0.elapsed().as_secs_f64() * 1e3;
        updates.push(UpdateTime { total_ms: (t - baseline).max(0.0), prepass_ms: None, glass_ms: None });
    }
    Ok(Timing { clock: Clock::WallClock, updates, baseline_ms: Some(baseline) })
}
