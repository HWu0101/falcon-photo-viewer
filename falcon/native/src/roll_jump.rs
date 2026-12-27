//! The Library's scroll bar. Keep the exact positions in Rust: the single
//! precision thumb fraction cannot address a tall roll to the nearest pixel.
use super::{Gear, MainWindow, Picture, RollSnapshot};
use crate::{
    library_record::DateSlot,
    roll_layout::RollLayout,
    roll_model::{Cut, ReviewRow},
    roll_panel::PanelImage,
    ui::{FilmItem, SelTileRow},
};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::sync::Arc;

#[derive(PartialEq)]
struct Layout {
    revision: u64,
    cut: Cut,
    tier: i32,
    travel: f64,
}

impl Layout {
    fn new(app: &MainWindow, shown: &RollSnapshot, travel: f64) -> Self {
        Self {
            revision: shown.revision,
            cut: shown.cut,
            tier: app.get_roll_jump_n(),
            travel,
        }
    }
}

struct Stop {
    offset: f64,
    date: Option<DateSlot>,
}

fn label_date(shown: &RollSnapshot, rank: usize) -> Option<DateSlot> {
    if !shown.reads_timeline_dates() || shown.cards() {
        return None;
    }
    let key = shown.order.photos[rank];
    Some(shown.folders[&key.folder].record.date(key.row as usize))
}

#[derive(Default)]
pub(super) struct Jump {
    layout: Option<Layout>,
    stops: Vec<Stop>,
    // (entry, second photo, request), sorted from the pointer outward.
    demand: Vec<(usize, bool, ReviewRow)>,
    focus: Option<usize>,
    asked: Option<([u32; 2], (falcon_color::Gamut, u64))>,
    pending: bool,
    // A review-only publication can rotate a preview without moving a stop.
    review_revision: u64,
}

impl Jump {
    pub(super) fn clear(&mut self, app: &MainWindow) {
        if self.layout.is_some() {
            app.set_roll_jump_labels(Default::default());
            app.set_roll_jump_details(Default::default());
            app.set_roll_jump_tiles(Default::default());
            *self = Self::default();
        }
    }

    /// A publication can add rows or settle a date sort between a press
    /// and the next frame. Follow the first preview, never its old rank.
    pub(super) fn seek(
        &self,
        app: &MainWindow,
        shown: &RollSnapshot,
        travel: f64,
        i: i32,
    ) -> Option<f64> {
        let layout = self.layout.as_ref()?;
        let i = usize::try_from(i).ok()?;
        let (_, _, row) = self
            .demand
            .iter()
            .find(|(j, second, _)| *j == i && !second)?;
        let old = row.source_snapshot();
        if travel <= 0.
            || layout.tier != app.get_roll_jump_n()
            || !same_view(old, shown)
            // New rows can extend travel, but a changed viewport invalidates the hit.
            || (old.layout.height() - layout.travel - (shown.layout.height() - travel)).abs() > 0.001
        {
            return None;
        }
        let photo = row.rebind(shown)?.key();
        if layout.travel == travel && same_order(old, shown) {
            return self.stops.get(i).map(|stop| stop.offset);
        }
        let first = shown.layout.tile_rect(0)?.y;
        let last = shown
            .layout
            .tile_rect(shown.item_count().checked_sub(1)?)?
            .y;
        Some(stop(
            shown.photo_rect(photo)?.y,
            first,
            last - first,
            travel,
        ))
    }

    fn sample(&mut self, app: &MainWindow, shown: &Arc<RollSnapshot>, layout: Layout) {
        let rows = shown.layout.jump_rows(layout.tier.max(0) as usize);
        let first = rows.first().map_or(0., |(_, r)| r.rect.y);
        let span = rows.last().map_or(0., |(_, r)| r.rect.y - first);
        let mut labels = Vec::<slint::SharedString>::with_capacity(rows.len());
        let mut details = Vec::<slint::SharedString>::with_capacity(rows.len());
        let mut tiles = Vec::with_capacity(rows.len());
        self.stops.clear();
        self.demand.clear();
        for (i, (band, row)) in rows.into_iter().enumerate() {
            // Place the first preview at the top and the last at the bottom.
            // The others sit at their proportional point in the viewport.
            self.stops.push(Stop {
                offset: stop(row.rect.y, first, span, layout.travel),
                date: label_date(shown, row.ranks.start),
            });
            let (label, full) = crate::roll_headings::jump_label(shown, band, row.ranks.start).unwrap_or_default();
            labels.push(label.into());
            details.push(full.into());
            let mut tile = SelTileRow::default();
            let mut add = |rank: usize, second: bool| {
                if let Some(bound) = shown.review_row(rank) {
                    let photo = bound.photo();
                    let key = photo.key();
                    let item = if second { &mut tile.b } else { &mut tile.a };
                    item.cloud = photo.node().record.picture_cloud(key.row as usize);
                    tile.has_b |= second;
                    self.demand.push((i, second, bound));
                }
            };
            if let Some(groups) = shown.card_groups() {
                // One cover per month, up to two from a year's collage.
                // A cloud-only card has no local cover; use its own placeholder.
                let covers = row.ranks.take(2).flat_map(|item| {
                    let group = &groups.groups[item];
                    let fallback = group.covers.is_empty().then_some(group.ranks.start);
                    group
                        .covers
                        .iter()
                        .filter_map(|key| shown.order.ranks.get(key).copied())
                        .chain(fallback)
                });
                for (j, rank) in covers.take(2).enumerate() {
                    add(rank, j != 0);
                }
            } else {
                for (j, rank) in row.ranks.take(2).enumerate() {
                    add(rank, j != 0);
                }
            }
            tiles.push(tile);
        }
        self.layout = Some(layout);
        self.pending = true;
        self.focus = None;
        app.set_roll_jump_tiles(ModelRc::new(VecModel::from(tiles)));
        app.set_roll_jump_labels(ModelRc::new(VecModel::from(labels)));
        app.set_roll_jump_details(ModelRc::new(VecModel::from(details)));
    }

    /// Date progress usually keeps both the order and the card covers.
    /// Leave the previews mounted. Only individual time labels can change.
    fn refresh(&mut self, app: &MainWindow, shown: &RollSnapshot, layout: &Layout) -> bool {
        let (Some(previous), Some((_, _, row))) = (&self.layout, self.demand.first()) else {
            return false;
        };
        let old = row.source_snapshot();
        if previous.tier != layout.tier
            || previous.travel != layout.travel
            || !same_view(old, shown)
            || !same_order(old, shown)
        {
            return false;
        }
        if shown.reads_timeline_dates() && !shown.cards() {
            let labels = app.get_roll_jump_labels();
            for (i, second, row) in &self.demand {
                if *second {
                    continue;
                }
                let date = label_date(shown, row.rank);
                if self.stops[*i].date == date {
                    continue;
                }
                self.stops[*i].date = date;
                let (label, full) =
                    crate::roll_headings::jump_label(shown, 0, row.rank).unwrap_or_default();
                let details = app.get_roll_jump_details();
                if details.row_data(*i).is_none_or(|old| old.as_str() != full) {
                    details.set_row_data(*i, full.into());
                }
                if labels.row_data(*i).is_none_or(|old| old.as_str() != label) {
                    labels.set_row_data(*i, label.into());
                }
            }
        }
        true
    }

    pub(super) fn frame(
        &mut self,
        app: &MainWindow,
        shown: &Arc<RollSnapshot>,
        pos: f64,
        travel: f64,
        picture: Option<&mut Picture>,
        gear: Option<&Gear>,
    ) {
        if !app.get_roll_jump_open() || travel <= 0. {
            if let (Some((px, colour)), Some(p)) = (self.asked.take(), picture) {
                p.roll_jump_thumbs(shown, &[], px, colour);
            }
            // Keep the wells and labels through the fade, never a queued read.
            if !app.get_roll_jump_shown() || travel <= 0. {
                self.clear(app);
            }
            return;
        }
        let layout = Layout::new(app, shown, travel);
        if self.layout.as_ref() != Some(&layout) {
            if self.refresh(app, shown, &layout) {
                self.layout = Some(layout);
            } else {
                self.sample(app, shown, layout);
            }
        }
        let current = self
            .stops
            .windows(2)
            .take_while(|w| (w[0].offset + w[1].offset) * 0.5 <= pos)
            .count();
        if app.get_roll_jump_current() != current as i32 {
            app.set_roll_jump_current(current as i32);
        }
        let (Some(picture), Some(gear)) = (picture, gear) else {
            return;
        };
        let h = (app.get_roll_jump_pitch() - 6.).max(2.) * 1.8 * app.window().scale_factor();
        let px = [(h * 1.5).round() as u32, h.round() as u32];
        let colour = (gear.colour)();
        if !self.pending
            && self.asked == Some((px, colour))
            && self.review_revision == shown.review_counts.source_revision
        {
            return;
        }
        let focus = usize::try_from(app.get_roll_jump_under()).unwrap_or(current);
        if self.focus != Some(focus) {
            self.demand
                .sort_by_key(|(i, second, _)| (i.abs_diff(focus), *i, *second));
            self.focus = Some(focus);
        }
        let rows: Vec<_> = self.demand.iter().map(|(_, _, row)| row.clone()).collect();
        let answers = picture.roll_jump_thumbs(shown, &rows, px, colour);
        self.asked = Some((px, colour));
        self.review_revision = shown.review_counts.source_revision;
        self.pending = false;
        let tiles = app.get_roll_jump_tiles();
        for ((i, second, _), answer) in self.demand.iter().zip(answers) {
            let mut tile = tiles.row_data(*i).expect("preview from this layout");
            let item = if *second { &mut tile.b } else { &mut tile.a };
            let mut next = FilmItem::default();
            match answer {
                PanelImage::Ready(image) => {
                    next.thumb = image;
                    next.valid = true;
                }
                PanelImage::CloudOnly => next.cloud = true,
                PanelImage::Pending => self.pending = true,
                PanelImage::Failed => {}
            }
            if item.valid != next.valid || item.cloud != next.cloud || item.thumb != next.thumb {
                *item = next;
                tiles.set_row_data(*i, tile);
            }
        }
    }
}

fn same_view(a: &RollSnapshot, b: &RollSnapshot) -> bool {
    a.cut == b.cut
        && a.layout.sizing() == b.layout.sizing()
        && a.folder_order == b.folder_order
        && a.folder_sort == b.folder_sort
        && a.merge_layer == b.merge_layer
        && Arc::ptr_eq(&a.expanded, &b.expanded)
        && a.order.timeline.as_ref().map(|t| t.sort())
            == b.order.timeline.as_ref().map(|t| t.sort())
}

fn same_order(a: &RollSnapshot, b: &RollSnapshot) -> bool {
    Arc::ptr_eq(&a.order.photos, &b.order.photos)
        && a.order.timeline.as_ref().map(Arc::as_ptr) == b.order.timeline.as_ref().map(Arc::as_ptr)
}

fn stop(y: f64, first: f64, span: f64, travel: f64) -> f64 {
    if span > 0. {
        (y - first) / span * travel
    } else {
        0.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::roll_layout::{CellSize, CutLayout, FixedCells, RollLayout};
    use crate::roll_model::{card_picture_fixture::Fixture, TimelineLevel};

    #[test]
    fn roll_jump_samples_real_height_across_sparse_groups_and_one_long_folder() {
        let mut runs: Vec<_> = (0..200).map(|i| i..i + 1).collect();
        runs.push(200..1500);
        let layout = CutLayout::Cells(FixedCells::new(1280., CellSize::MEDIUM, &runs));
        let stops = layout.jump_rows(25);
        let first = layout.tile_rect(0).unwrap();
        let last = layout.tile_rect(1499).unwrap();
        assert_eq!(stops.len(), 25);
        assert_eq!(stops.first().unwrap().1.ranks.start, 0);
        assert_eq!(stops.last().unwrap().1.ranks.end, 1500);
        assert!(stops[8].0 < 200);
        assert_eq!(stops[21].0, 200);
        for (i, (band, row)) in stops.iter().enumerate() {
            let y = first.y + (last.y - first.y) * i as f64 / 24.;
            assert!((row.rect.y - y).abs() <= first.h + 48.);
            assert!(runs[*band].contains(&row.ranks.start));
        }
        let tall = CutLayout::Cells(FixedCells::ungrouped(600., CellSize::MEDIUM, 300_000));
        let rows = tall.jump_rows(200);
        assert_eq!(rows.len(), 64);
        assert_eq!(rows.last().unwrap().1.ranks.end, 300_000);
        assert!(rows.windows(2).all(|w| w[0].1.rect.y < w[1].1.rect.y));
    }

    #[test]
    fn roll_jump_follows_the_pressed_photo_through_publications_only_in_the_same_view() {
        let app = crate::test_rig::boot_photo_scaled(900., 700., 1.5);
        app.set_library_view(true);
        app.set_roll_bar_vis(0.2);
        crate::test_rig::flush_tree();
        let mut source = Fixture::new(580.);
        let shown = source.snapshot(TimelineLevel::AllPhotos);
        let travel = shown.layout.height() - 300.;
        let mut jump = Jump::default();
        jump.sample(&app, &shown, Layout::new(&app, &shown, travel));
        let mut fresh = (*shown).clone();
        fresh.revision += 1;
        let before = jump.seek(&app, &shown, travel, 2).unwrap();
        assert_eq!(jump.seek(&app, &fresh, travel, 2), Some(before));

        // The time can change even when a date answer moves no photos.
        // The list and thumbnail models stay mounted across that update.
        let labels = app.get_roll_jump_labels();
        let tiles = app.get_roll_jump_tiles();
        let old_label = labels.row_data(0).unwrap();
        let key = fresh.order.photos[0];
        let record = &mut fresh.folders.get_mut(&key.folder).unwrap().record;
        Arc::make_mut(record).set_date(key.row as usize, crate::library_record::DateSlot::Unread);
        assert!(jump.refresh(&app, &fresh, &Layout::new(&app, &fresh, travel)));
        assert_eq!(app.get_roll_jump_labels(), labels);
        assert_eq!(app.get_roll_jump_tiles(), tiles);
        assert_ne!(labels.row_data(0).unwrap(), old_label);

        // A date reorder moves the two previewed rows. The pressed photo wins
        // over the row now occupying the same place.
        let rank = |i| {
            jump.demand
                .iter()
                .find(|(j, second, _)| *j == i && !second)
                .unwrap()
                .2
                .rank
        };
        let (a, b) = (rank(2), rank(5));
        let (ka, kb) = (fresh.order.photos[a], fresh.order.photos[b]);
        Arc::make_mut(&mut fresh.order.photos).swap(a, b);
        Arc::make_mut(&mut fresh.order.ranks).extend([(ka, b), (kb, a)]);
        let after = jump.seek(&app, &shown, travel, 5).unwrap();
        assert_ne!(before, after);
        assert_eq!(jump.seek(&app, &fresh, travel, 2), Some(after));
        let mut resized = fresh.clone();
        resized.layout = fresh
            .layout
            .resized(581.0.into(), CellSize::MEDIUM)
            .unwrap();
        assert_eq!(jump.seek(&app, &resized, travel, 2), None);
        let mut resorted = fresh.clone();
        resorted.folder_order.descending = !fresh.folder_order.descending;
        assert_eq!(jump.seek(&app, &resorted, travel, 2), None);
        let other = crate::roll_model::Node::saving_fixture(0, "R/Elsewhere".into(), &[]);
        fresh.folders.insert(0, other);
        assert_eq!(jump.seek(&app, &fresh, travel, 2), None);
    }

    #[test]
    fn roll_jump_uses_the_displayed_date_and_card_covers_and_rejects_stale_places() {
        let app = crate::test_rig::boot_photo_scaled(900., 700., 1.5);
        app.set_library_view(true);
        app.set_roll_bar_vis(0.2);
        crate::test_rig::flush_tree();
        let mut jump = Jump::default();
        let mut source = Fixture::new(580.);
        for level in [
            TimelineLevel::AllPhotos,
            TimelineLevel::Days,
            TimelineLevel::Months,
            TimelineLevel::Years,
        ] {
            let shown = source.snapshot(level);
            let travel = 20_000_123.125;
            let layout = Layout::new(&app, &shown, travel);
            assert!(layout.tier >= 12);
            assert_eq!(jump.seek(&app, &shown, travel, 0), None);
            jump.sample(&app, &shown, layout);
            let labels = app.get_roll_jump_labels();
            assert_eq!(jump.seek(&app, &shown, travel, 0), Some(0.));
            assert_eq!(
                jump.seek(&app, &shown, travel, labels.row_count() as i32 - 1),
                Some(travel)
            );
            assert_eq!(jump.seek(&app, &shown, travel - 1., 0), None);
            let (entry, _, row) = jump
                .demand
                .iter()
                .find(|(_, second, row)| !*second && row.photo().key().row < 32)
                .unwrap();
            let year = 2010 + row.photo().key().row / 4;
            let want = match level {
                TimelineLevel::AllPhotos | TimelineLevel::Days => {
                    assert_eq!(app.get_roll_jump_details().row_data(*entry).unwrap().as_str(),
                        format!("1 January {year} · 12:00"));
                    format!("{year}-01-01 · 12:00")
                }
                TimelineLevel::Months => format!("January {year}"),
                TimelineLevel::Years => format!("{year}"),
            };
            assert_eq!(labels.row_data(*entry).unwrap().as_str(), want);
            if let Some(groups) = shown.card_groups() {
                for (_, _, row) in &jump.demand {
                    let group = &groups.groups[groups.group_at(row.rank).unwrap()];
                    assert!(group.only_cloud || group.covers.contains(&row.photo().key()));
                }
                assert!(app
                    .get_roll_jump_tiles()
                    .iter()
                    .any(|tile| tile.a.cloud || tile.b.cloud));
            }
        }
    }
}
