//! The displayed date state: bounded view reports and the note/reading line. No file reads.
use crate::{
    head_service::PhotoKey,
    i18n::tr,
    roll_layout::RollLayout,
    roll_model::{Cut, DateProgress, Progress, RollSnapshot},
    roll_thumbs::DateWork,
    ui::MainWindow,
};
use std::{ops::Range, sync::Arc, time::{Duration, Instant}};

/// A quiet 200 ms distinguishes a rest from the gaps between wheel/touchpad messages.
/// Only the person's movement advances this clock; an anchor restoration does not.
const REST: Duration = Duration::from_millis(200);

struct Report {
    order: Arc<Vec<PhotoKey>>,
    cut: Cut,
    ranks: Range<usize>,
    resting: bool,
}

pub(super) struct Dates {
    report: Option<Report>,
    resting_at: Instant,
    work: DateWork,
    sample: (Instant, usize),
    rate: Option<f64>,
    published: Option<PublicationInput>,
}
impl Dates {
    pub(super) fn new(now: Instant) -> Self {
        Self { report: None, resting_at: now, work: DateWork::default(), sample: (now, 0), rate: None, published: None }
    }
    pub(super) fn moved(&mut self, now: Instant) { self.resting_at = now + REST; }
    pub(super) fn accept(&mut self, work: DateWork, now: Instant) {
        // No cached-date increment enters this channel. Reset the baseline across idle gaps,
        // rather than treating discovery's wait for another folder as drive reading time.
        if work.active && !self.work.active {
            self.sample = (now, self.work.reads);
        }
        let elapsed = now.saturating_duration_since(self.sample.0).as_secs_f64();
        let reads = work.reads.saturating_sub(self.sample.1);
        if reads > 0 && elapsed > 0.0 { self.rate = Some(reads as f64 / elapsed); }
        self.work = work;
    }
    /// Return an input only when its immutable photo order, ranks or moving/resting state changes.
    pub(super) fn view(&mut self, snapshot: &RollSnapshot, pos: f64, height: f64,
        moved: bool, now: Instant) -> Option<(Range<usize>, bool)> {
        if moved { self.moved(now); }
        if !snapshot.reads_timeline_dates() { self.report = None; return None; }
        let resting = now >= self.resting_at;
        let rows = snapshot.layout.rows_in(pos..pos + height.max(0.0));
        let ranks = match (rows.first(), rows.last()) {
            (Some(first), Some(last)) => snapshot.photo_range(first.ranks.start..last.ranks.end),
            _ => 0..0,
        };
        if self.report.as_ref().is_some_and(|last| Arc::ptr_eq(&last.order, &snapshot.order.photos)
            && last.cut == snapshot.cut && last.ranks == ranks && last.resting == resting) { return None; }
        self.report = Some(Report { order: snapshot.order.photos.clone(), cut: snapshot.cut, ranks: ranks.clone(), resting });
        Some((ranks, resting))
    }
    pub(super) fn publish(&mut self, app: &MainWindow, asked: Cut, shown: Option<&RollSnapshot>) {
        let counts = shown.map_or_else(DateProgress::default, |s| s.date_progress);
        let timeline = matches!(asked, Cut::Timeline(_))
            && app.get_roll_timeline_sort_method() == crate::support::SortMethod::Taken.as_i32();
        let remaining = timeline.then_some(self.rate).flatten().map(|rate| counts.unread as f64 / rate);
        let input = PublicationInput {
            timeline,
            shown_timeline: shown.is_some_and(|s| matches!(s.cut, Cut::Timeline(_))),
            discovery: shown.is_none_or(|s| s.progress == Progress::Walking),
            counts, active: self.work.active,
            estimate: remaining.map(estimate),
        };
        if self.published.as_ref() == Some(&input) { return; }
        let output = publication(&input);
        app.set_roll_putting_dates_in_order(output.note);
        app.set_roll_date_progress_on(output.on);
        app.set_roll_date_progress_text(output.text.into());
        app.set_roll_date_cloud_text(output.cloud.into());
        self.published = Some(input);
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct PublicationInput {
    timeline: bool,
    shown_timeline: bool,
    discovery: bool,
    counts: DateProgress,
    active: bool,
    estimate: Option<Estimate>,
}
#[derive(Debug, PartialEq, Eq)]
struct Publication { note: bool, on: bool, text: String, cloud: String }
fn publication(input: &PublicationInput) -> Publication {
    let c = input.counts;
    let note = input.timeline && if input.shown_timeline { c.putting_in_order } else { c.unread != 0 };
    let on = input.timeline && input.active && c.unread != 0;
    if !on { return Publication { note, on, text: String::new(), cloud: String::new() }; }
    let total = c.read + c.unread;
    let mut text = if input.discovery {
        tr_format!("Reading dates: {read} of about {total}", read = c.read, total = total)
    } else {
        tr_format!("Reading dates: {read} of {total}", read = c.read, total = total)
    };
    if let Some(estimate) = input.estimate { text.push_str(" · "); text.push_str(&estimate.words()); }
    let cloud = if c.cloud == 0 { String::new() } else {
        tr_plural!(c.cloud, "1 only in the cloud stays on its file date", "{n} only in the cloud stay on their file date")
    };
    Publication { note, on, text, cloud }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Estimate { LessMinute, Minute, FewMinutes, Minutes(u64), Hours(u64) }
/// The minute and hour ranges with a numeric count always start above one.
impl Estimate {
    fn words(self) -> String {
        match self {
            Self::LessMinute => tr("less than a minute").into(),
            Self::Minute => tr("about a minute").into(),
            Self::FewMinutes => tr("a few minutes").into(),
            Self::Minutes(n) => tr_format!("about {minutes} minutes", minutes = n),
            Self::Hours(n) => tr_format!("about {hours} hours", hours = n),
        }
    }
}
fn estimate(seconds: f64) -> Estimate {
    if seconds < 60.0 { Estimate::LessMinute }
    else if seconds < 120.0 { Estimate::Minute }
    else if seconds < 600.0 { Estimate::FewMinutes }
    else if seconds < 5400.0 { Estimate::Minutes((seconds / 300.0).round() as u64 * 5) }
    else { Estimate::Hours((seconds / 3600.0).round() as u64) }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input() -> PublicationInput {
        PublicationInput { timeline: true, shown_timeline: true, discovery: true, active: true,
            counts: DateProgress { read: 18_400, unread: 221_600, cloud: 40,
                putting_in_order: true, ..Default::default() }, estimate: None }
    }
    /// Falsifiers: use complete as activity; exclude remembered dates from the Timeline cloud count;
    /// drop the discovery qualification or seed an estimate from cached dates; group a number's digits with a
    /// comma (`18,400`, `1,200`): every number the app shows is plain digits (the owner, 19 November 2026).
    #[test]
    fn progress_words_growth_cached_dates_and_activity() {
        let mut i = input();
        let p = publication(&i);
        assert_eq!(p.text, "Reading dates: 18400 of about 240000");
        assert_eq!(p.cloud, "40 only in the cloud stay on their file date");
        i.counts.unread += 1000;
        assert_eq!(publication(&i).text, "Reading dates: 18400 of about 241000");
        i.discovery = false;
        assert_eq!(publication(&i).text, "Reading dates: 18400 of 241000");
        i.counts.cloud = 1;
        assert_eq!(publication(&i).cloud, "1 only in the cloud stays on its file date");
        i.counts.cloud = 1_200;
        assert_eq!(publication(&i).cloud, "1200 only in the cloud stay on their file date");
        i.counts.cloud = 0;
        assert!(publication(&i).cloud.is_empty());
        i.active = false; // The walk alone can leave complete false.
        assert!(!publication(&i).on);
        i.active = true; i.timeline = false;
        assert!(!publication(&i).on);
        assert!(!publication(&i).note);
    }
    /// Falsifiers: leave a time unit or the cloud sentence in English, drop the count for one
    /// cloud photo, or keep the approximate total after discovery ends.
    #[test]
    fn chinese_date_progress_keeps_discovery_and_cloud_counts_distinct() {
        crate::i18n::use_test_pack("zh-CN", "none", include_str!("../translations/zh-CN.json"));
        let mut i = input();
        let p = publication(&i);
        assert_eq!(p.text, "正在读取日期：18400 / 约 240000");
        assert_eq!(p.cloud, "仅存于云端的 40 张照片沿用文件日期");
        i.discovery = false;
        i.counts.cloud = 1;
        assert_eq!(publication(&i).cloud, "仅存于云端的 1 张照片沿用文件日期");
        for (seconds, words) in [
            (0.0, "不到 1 分钟"), (60.0, "约 1 分钟"), (120.0, "几分钟"),
            (600.0, "约 10 分钟"), (5400.0, "约 2 小时"),
        ] {
            i.estimate = Some(estimate(seconds));
            assert_eq!(publication(&i).text, format!("正在读取日期：18400 / 240000 · {words}"));
        }
        crate::i18n::use_english();
    }
    /// Falsifier: raise the note just because Timeline is requested, or ignore the first-view latch.
    #[test]
    fn note_bridges_pending_order_then_follows_the_model() {
        let mut i = input(); i.shown_timeline = false; i.active = false;
        assert!(publication(&i).note);
        i.shown_timeline = true; i.counts.putting_in_order = false;
        assert!(!publication(&i).note);
        i.shown_timeline = false; i.counts.unread = 0;
        assert!(!publication(&i).note, "fully remembered tree");
        i.counts.putting_in_order = true; i.timeline = false;
        assert!(!publication(&i).note, "return to Folder wins");
    }
    /// Falsifier: measure read count from resolved/cached dates, or include the idle discovery wait.
    #[test]
    fn supplied_clock_needs_actual_reads_before_an_estimate() {
        let start = Instant::now();
        let mut dates = Dates::new(start);
        dates.accept(DateWork { active: true, reads: 0 }, start);
        assert_eq!(dates.rate, None);
        dates.accept(DateWork { active: true, reads: 10 }, start + Duration::from_secs(2));
        assert_eq!(dates.rate, Some(5.0));
        dates.accept(DateWork { active: false, reads: 10 }, start + Duration::from_secs(3));
        dates.accept(DateWork { active: true, reads: 10 }, start + Duration::from_secs(100));
        dates.accept(DateWork { active: true, reads: 20 }, start + Duration::from_secs(102));
        assert_eq!(dates.rate, Some(5.0));
    }
    /// Falsifier: move any strict wording boundary or round minute estimates to individual minutes.
    #[test]
    fn every_estimate_word_at_its_boundary() {
        for (seconds, words) in [
            (0.0, "less than a minute"), (59.999, "less than a minute"),
            (60.0, "about a minute"), (119.999, "about a minute"),
            (120.0, "a few minutes"), (599.999, "a few minutes"),
            (600.0, "about 10 minutes"), (749.0, "about 10 minutes"),
            (750.0, "about 15 minutes"), (5399.0, "about 90 minutes"),
            (5400.0, "about 2 hours"), (12600.0, "about 4 hours"),
        ] { assert_eq!(estimate(seconds).words(), words); }
    }
}
