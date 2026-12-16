//! Injected compact records through the real order, cover selector and card layout.
use super::*;
use crate::library_record::FileFacts;
use falcon_decode::{Shot, SrcKind};

pub(crate) struct Fixture { core: Core }
impl Fixture {
    /// Eight local years, four photos each, followed by one entirely cloud-only year.
    /// Date taken places cloud-only photos by their file's own date, so the four cloud files
    /// carry a modified time in that last year (noon on 1 January stays in it in any time zone).
    pub(crate) fn new(width: f64) -> Self {
        let path = PathBuf::from("R/CardFixture");
        let date = |row: usize| crate::support::exif_datetime_epoch(&format!("{}:01:01 12:00:00", 2010 + row / 4)).unwrap() + (row % 4) as i64;
        let shots: Vec<_> = (0..36).map(|row| Shot { id: row, name: format!("p{row:06}"),
            has_raw: false, has_jpg: true, raw: None, jpg: Some(path.join(format!("p{row:06}.jpg"))),
            kind: SrcKind::Jpeg, cloud_placeholder: row >= 32, sniffed: None }).collect();
        let mut record = FolderRecord::from_shots(FolderIx::of(path.to_str().unwrap()), Tags::NONE, &shots, |path| {
            let row: usize = path.file_stem().unwrap().to_str().unwrap()[1..].parse().unwrap();
            let modified = (row >= 32).then(|| std::time::UNIX_EPOCH + std::time::Duration::from_secs(date(row) as u64));
            Some(FileFacts { len: 1, modified, cloud: row >= 32, hidden_system: false })
        });
        for row in 0..36 { record.set_date(row, DateSlot::Known(date(row))); }
        let mut core = Core::new(width, CellSize::MEDIUM);
        core.install(Node { ix: 0, parent: None, path: Arc::new(path), children: 0, record: Arc::new(record),
            number_plan: Arc::default(), fallback: Arc::from([]), month_fallback: Arc::new(HashMap::new()), dates_at_listing: false, placement_ready: true });
        core.progress = Progress::Finished;
        Self { core }
    }
    pub(crate) fn snapshot(&mut self, level: TimelineLevel) -> Arc<RollSnapshot> {
        self.core.apply(Command::Cut(Cut::Timeline(level)));
        Arc::new(self.core.build())
    }
    pub(crate) fn mark(&mut self, row: u32, marks: u8) -> Arc<RollSnapshot> {
        self.core.apply(Command::Marks(0, vec![(row, marks)]));
        Arc::new(self.core.build())
    }
}
