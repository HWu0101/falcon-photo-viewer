//! GridThumb's border-colour timing, kept only for tiles in the picture. Theme.anim is
//! always 120 ms: the Interface motion setting does not gate that reference's border.
use super::*;

#[derive(Clone, Copy)]
struct Fade {
    from: f32,
    to: f32,
    start: u64,
    duration: u64,
}
impl Fade {
    fn value(self, now: u64) -> f32 {
        let progress = if self.duration == 0 {
            1.0
        } else {
            (now.saturating_sub(self.start) as f32 / self.duration as f32).min(1.0)
        };
        let eased = i_slint_core::animations::easing_curve(
            &i_slint_core::animations::EasingCurve::CubicBezier([0.25, 0.1, 0.25, 1.0]),
            progress,
        );
        self.from + (self.to - self.from) * eased
    }
}

#[derive(Default)]
pub(super) struct Outline {
    initialized: bool,
    current: Option<PhotoKey>,
    fades: HashMap<PhotoKey, Fade>,
}
impl Outline {
    pub(super) fn value(&self, key: PhotoKey, now: u64) -> f32 {
        self.fades
            .get(&key)
            .map_or(u8::from(self.current == Some(key)) as f32, |fade| {
                fade.value(now)
            })
    }
    pub(super) fn pending(&self) -> bool {
        !self.fades.is_empty()
    }

    #[cfg(test)]
    pub(super) fn measure(&self, m: &mut crate::roll_measure::Memory) {
        m.map("picture.cpu", &self.fades);
    }

    /// Returns only visible cells whose line may need patching, including the final endpoint.
    pub(super) fn update(
        &mut self,
        current: Option<PhotoKey>,
        snapshot: &RollSnapshot,
        visible: &Range<usize>,
        hot: Option<PhotoKey>,
        now: u64,
        duration: u64,
    ) -> Vec<(PhotoKey, f32)> {
        let in_view = |key: &PhotoKey| {
            snapshot.item_for(*key).is_some_and(|rank| visible.contains(&rank))
        };
        self.fades.retain(|key, _| in_view(key));
        let mut changed = Vec::new();
        if !self.initialized {
            self.current = current;
            self.initialized = true;
        } else if self.current != current {
            for (key, target) in self
                .current
                .map(|key| (key, 0.0))
                .into_iter()
                .chain(current.map(|key| (key, 1.0)))
            {
                if in_view(&key) {
                    let from = self.value(key, now);
                    if from == target {
                        self.fades.remove(&key);
                    } else {
                        self.fades.insert(
                            key,
                            Fade {
                                from,
                                to: target,
                                start: now,
                                duration,
                            },
                        );
                    }
                }
            }
            self.current = current;
        }
        self.fades.retain(|&key, fade| {
            let finished = now.saturating_sub(fade.start) >= fade.duration || hot == Some(key);
            changed.push((key, if finished { fade.to } else { fade.value(now) }));
            !finished
        });
        changed
    }
}

/// Slint's animation clock, read WITHOUT tracking (IDLEDRAW, 27 November 2026). The roll draws in `BeforeRendering`,
/// which Slint runs inside the frame's own property tracking (`draw_contents`), and Slint writes this clock at every
/// turn of its event loop: a tracked read here made every turn ask for a frame, so a settled Library drew about 120
/// frames a second for ever. A fade that is still running asks for its next frame itself (`animation_tick` in
/// `Picture::draw_rims`, only while `pending`), so it still draws at every frame until it lands, and then nothing asks.
/// The row: `roll_idle_draw_tests.rs`.
pub(super) fn now() -> u64 {
    i_slint_core::properties::evaluate_no_tracking(i_slint_core::animations::current_tick).as_millis()
}
