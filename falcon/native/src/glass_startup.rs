//! Diagnostic startup totals and present milestones, independent of rolling frame counters.
use std::time::{Duration, Instant};
use i_slint_renderer_femtovg::frame_trace::Frame;
#[cfg(windows)]
use slint::wgpu_29::wgpu;

/// The private packaging run records a stage identifier without writing shader text or paths.
#[cfg(windows)]
pub(crate) fn observe_compilation() {
    use std::hash::{DefaultHasher, Hash, Hasher};
    static DEVICES: std::sync::Mutex<std::collections::BTreeMap<usize, usize>> =
        std::sync::Mutex::new(std::collections::BTreeMap::new());
    wgpu::hal::dx12::startup_trace::observe_stages(|device, label, source, entry, profile, elapsed| {
        let device = {
            let mut devices = DEVICES.lock().unwrap();
            let next = devices.len() + 1;
            *devices.entry(device).or_insert(next)
        };
        let mut hash = DefaultHasher::new();
        source.hash(&mut hash);
        crate::support::log_event(&format!(
            "shader probe: device={device} label={label:?} entry={entry} profile={profile} hlsl={:016x} compile_us={}",
            hash.finish(), elapsed.as_micros()
        ));
    });
}

/// Some photo pipelines depend on the file type, its colour or the output display.
/// The extra packaging pass calls their ordinary constructors on a real DirectX device.
#[cfg(windows)]
pub(crate) fn photo_stages(device: &wgpu::Device) -> Result<(), Box<dyn std::error::Error>> {
    crate::support::ColorTransform::new(device);
    falcon_gpu::YuvConvert::new(device)?;
    falcon_gpu::roll::RollRenderer::new(device);
    // LAG4 (1 December 2026): the big panels' list fade (`first_use` makes it after the first picture, which the
    // capture run may end before): its two stages are in the shipped table by this.
    let _ = crate::first_use::make_fade(device, crate::glass_backdrop::FADE_TEXTURE.0, crate::glass_backdrop::FADE_TEXTURE.1);
    falcon_gpu::GpuDeveloper::prepare_dx12_photo_shaders()?;
    Ok(())
}

#[derive(Default)]
pub(crate) struct Split {
    pub compiler: Option<String>,
    pub stages: Option<u32>,
    pub shipped: Option<u32>,
    pub hits: Option<u32>,
    pub psos: Option<u32>,
    pub translate: Duration,
    pub compile: Duration,
    pub pso: Duration,
}
pub(crate) fn summary(backend: &str, total: Duration, split: Split) -> String {
    // Round each measured part to whole microseconds; derive the displayed remainder and total
    // in that same unit, so the displayed values add exactly, including sub-millisecond starts.
    let parts = [split.translate, split.compile, split.pso].map(|d| d.as_micros());
    let total = total.as_micros();
    let other = total.checked_sub(parts.iter().sum()).expect("startup parts fit the warm scope");
    let count = |n: Option<u32>| n.map_or(String::new(), |n| n.to_string());
    let time = |n| if split.stages.is_some() { format!("{n}us") } else { String::new() };
    let mut line = format!("boot: glass preparation backend={backend} compiler={:?} stages={} stage_cache_hits={} psos={} translate={} compile={} pso={} other={}us total={}us",
        split.compiler.unwrap_or_default(), count(split.stages), count(split.hits), count(split.psos),
        time(parts[0]), time(parts[1]), time(parts[2]), other, total);
    if let (Some(stages), Some(shipped)) = (split.stages, split.shipped) {
        line.push_str(&format!(" shipped_stages={shipped} compiled_stages={}", stages - shipped));
    }
    line
}

#[derive(Default)]
pub(crate) struct Presents {
    epoch: Option<u64>,
    first: bool,
    glass: bool,
}
impl Presents {
    pub(crate) fn new(epoch: Option<u64>) -> Self { Self { epoch, ..Self::default() } }
    pub(crate) fn observe(&mut self, frame: &Frame, full: Option<u64>, boot: Instant, pre_main_ms: u64, epoch: Option<u64>) -> Vec<String> {
        // A later diagnostic interval cannot establish what the unobserved startup presents contain.
        if self.epoch.is_none() || self.epoch != epoch { self.epoch = None; return Vec::new(); }
        if self.first && self.glass { return Vec::new(); }
        let Some(at) = frame.presented_at.filter(|_| frame.presented) else { return Vec::new() };
        let ms = pre_main_ms + at.saturating_duration_since(boot).as_millis() as u64;
        let mut lines = Vec::new();
        if !self.first {
            self.first = true;
            lines.push(format!("boot: first present {ms} ms boot-clock"));
        }
        if !self.glass && full == Some(frame.id) {
            self.glass = true;
            lines.push(format!("boot: first full-glass present {ms} ms boot-clock"));
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_present_requires_real_completion_and_the_same_full_frame() {
        let boot = Instant::now();
        let mut p = Presents::new(Some(1));
        let mut f = Frame::default();
        f.id = 7;
        f.presented_at = Some(boot + Duration::from_millis(20));
        assert!(p.observe(&f, Some(7), boot, 13, Some(1)).is_empty());
        f.presented = true;
        assert_eq!(p.observe(&f, None, boot, 13, Some(1)), ["boot: first present 33 ms boot-clock"]);
        f.id = 8;
        assert!(p.observe(&f, Some(7), boot, 13, Some(1)).is_empty());
        assert_eq!(p.observe(&f, Some(8), boot, 13, Some(1)), ["boot: first full-glass present 33 ms boot-clock"]);
        assert!(p.observe(&f, Some(8), boot, 13, Some(1)).is_empty());
    }
    /// Falsifier: initialize or rearm the startup observer from the current diagnostic interval.
    #[test]
    fn startup_present_never_relabels_late_or_interrupted_diagnostics_as_boot() {
        let boot = Instant::now();
        let mut f = Frame::default();
        f.id = 1;
        f.presented = true;
        f.presented_at = Some(boot + Duration::from_secs(600));
        let mut off_at_boot = Presents::new(None);
        assert!(off_at_boot.observe(&f, Some(1), boot, 0, Some(1)).is_empty());
        let mut interrupted = Presents::new(Some(1));
        assert!(interrupted.observe(&f, Some(1), boot, 0, Some(3)).is_empty());
        // Even a stale caller cannot rearm an interrupted boot trace.
        assert!(interrupted.observe(&f, Some(1), boot, 0, Some(1)).is_empty());
    }

}
