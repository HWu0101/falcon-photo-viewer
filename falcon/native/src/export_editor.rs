//! Watermark and preset editing for the export sheet.
//!
//! State construction starts font enumeration and installs the picker model.
//! Restore settings at the original boot positions; wire the export callbacks;
//! run the logo drain, font drains, preview and captions at their timer positions.
//!
//! Readable by others: transfers reads the remembered path and cached raster,
//! loads a logo through the same loader, and fills the cache through
//! Shared::cache_export_logo. Display colour resets font strips through
//! Shared::invalidate_watermark_font_strips_for_gamut. Opening routes picked
//! paths to Shared::request_picked_watermark. Settings reads the path and presets,
//! publishes the boot captions, and retains a last-frame pick through
//! Shared::finish_picked_watermark.

use crate::*;
use crate::window_state::Frame;

type WatermarkPixels = (Vec<u8>, u32, u32);
type TextFont = (Vec<u8>, u32);
type FontMap = HashMap<String, (PathBuf, u32)>;
type FontListing = (Vec<String>, FontMap);
type FontStrip = (u64, String, Vec<u8>, u32, u32, bool);
type ExampleKey = (bool, i32, String, i32, i32, i32);

pub(crate) struct State {
    export_snapshot: Rc<RefCell<Option<(WmPreset, i32)>>>,
    pub(crate) export_image_path: Rc<RefCell<String>>,
    pub(crate) wm_cache: Rc<RefCell<Option<WatermarkPixels>>>,
    ui_font: Rc<RefCell<Option<TextFont>>>,
    font_map: Rc<RefCell<FontMap>>,
    pub(crate) export_presets: Rc<RefCell<Vec<WmPreset>>>,
    wm_preset_model: Rc<slint::VecModel<slint::SharedString>>,
    wm_tips_model: Rc<slint::VecModel<slint::SharedString>>,
    wm_briefs_model: Rc<slint::VecModel<PresetBrief>>,
    wm_fonts_model: Rc<slint::VecModel<WmFontRow>>,
    wm_font_rows: Rc<RefCell<HashMap<String, usize>>>,
    wm_strips_armed: Rc<Cell<bool>>,
    wm_strips_started: Rc<Cell<bool>>,
    wm_strip_gen: Rc<Cell<u64>>,
    start_wm_strips: Rc<dyn Fn()>,
    wm_sample: Rc<RefCell<Option<WatermarkPixels>>>,
    wm_sample_src: Rc<Cell<Gamut>>, // v0.8.100 (A2): the held sample's SOURCE gamut
    wm_photo_cm: Rc<Cell<u64>>, // v0.8.100 (A2): the CM key the preview was baked at
    wm_preview_dirty: Rc<Cell<bool>>,
    wm_logo_sig: Rc<Cell<u64>>,
    wm_sample_slot: Arc<Mutex<Option<WmSampleDrop>>>, // N20
    wm_sample_req: Arc<AtomicU64>, // N20
    wm_bake_slot: Arc<Mutex<Vec<WmBake>>>, // v0.8.151 (F5): the off-thread colour bakes
    wm_bake_inflight: Arc<WmBakeInflight>, // v0.8.153 (Y9): one per flavour at a time
    wm_logo_slot: Arc<Mutex<Option<WmLogoDrop>>>, // v0.8.151 (F5): the off-thread logo load
    wm_logo_req: Arc<AtomicU64>,
    local: Local,
}

struct Local {
    font_list_rx: Receiver<FontListing>,
    wm_strip_rx: Receiver<FontStrip>,
    wm_example_key: Rc<RefCell<ExampleKey>>,
}

impl State {
    pub(crate) fn new(app: &MainWindow) -> Self {
        // v0.8.120 (design-sweep O10): the preset editor's staged-edit snapshot — the live recipe plus
        // the ticked preset index, captured on entry and restored by every non-Save exit. `None` = no
        // editing session is open (also the state a Save leaves behind: a commit consumes it).
        let export_snapshot: Rc<RefCell<Option<(WmPreset, i32)>>> = Rc::new(RefCell::new(None));
        // Watermark/export sheet state: chosen logo path + its decoded RGBA (kept Rust-side, never
        // passed through Slint) + the saved presets + their name model.
        let export_image_path = Rc::new(RefCell::new(String::new()));
        let wm_cache: Rc<RefCell<Option<WatermarkPixels>>> = Rc::new(RefCell::new(None));
        // The Text watermark's CURRENT font (bytes + face index) — loaded lazily from the selected
        // family (or a default), cached, and cleared when the family changes.
        let ui_font: Rc<RefCell<Option<TextFont>>> = Rc::new(RefCell::new(None));
        // Installed-font picker: family → (file, face index), enumerated once on a background thread.
        let font_map: Rc<RefCell<HashMap<String, (PathBuf, u32)>>> = Rc::new(RefCell::new(HashMap::new()));
        let (font_list_tx, font_list_rx) = channel::<(Vec<String>, HashMap<String, (PathBuf, u32)>)>();
        std::thread::spawn(move || {
            let _ = font_list_tx.send(enumerate_fonts());
        });
        let export_presets = Rc::new(RefCell::new(Vec::<WmPreset>::new()));
        let wm_preset_model = Rc::new(slint::VecModel::<slint::SharedString>::default());
        // v0.8.154 (A7, ruling Q25): the row-parallel recipe tooltips. Written ONLY by
        // `publish_presets`, beside the names — see its note.
        let wm_tips_model = Rc::new(slint::VecModel::<slint::SharedString>::default());
        // queue 34 (§1.D): the row-parallel preset BRIEFS (the four chips). Same writer, same walk.
        let wm_briefs_model = Rc::new(slint::VecModel::<PresetBrief>::default());
        // v0.8.90: the picker model rows are WmFontRow (name + typeface-preview strip slot) now.
        let wm_fonts_model = Rc::new(slint::VecModel::<WmFontRow>::default());
        app.set_wm_fonts(wm_fonts_model.clone().into());
        // ── v0.8.90: font-picker typeface-preview strips (owner-approved on the font_probe numbers) ──
        // ONE lazy background producer renders every family's own name at WM_STRIP_PX (export_words.rs) and
        // streams the strips here; the tick lands them into the model rows (drain_wm_strips). The model
        // itself IS the process-lifetime cache (~a few MB of RGBA strips) — a second sheet-open renders
        // nothing. `wm_font_rows` = name→row-index for O(1) landing; `armed` latches on the FIRST
        // export-sheet open (users who never watermark pay zero); `started` = the producer for the
        // current `gen` is running/done; `gen` tags sends so a producer made stale mid-run (output-gamut
        // switch → new text colour) is dropped at the drain.
        let wm_font_rows: Rc<RefCell<HashMap<String, usize>>> = Rc::new(RefCell::new(HashMap::new()));
        let (wm_strip_tx, wm_strip_rx) = channel::<(u64, String, Vec<u8>, u32, u32, bool)>();
        let wm_strips_armed = Rc::new(Cell::new(false));
        let wm_strips_started = Rc::new(Cell::new(false));
        let wm_strip_gen = Rc::new(Cell::new(0u64));
        // LAZY start: fires only when BOTH the export sheet has been opened once (armed) AND the font
        // enumeration has landed (rows exist). Called from on_open_export and retried each tick (a
        // two-Cell early-out when idle), so whichever condition lands last starts the one run.
        let start_wm_strips: Rc<dyn Fn()> = {
            let armed = wm_strips_armed.clone();
            let started = wm_strips_started.clone();
            let genc = wm_strip_gen.clone();
            let fmap = font_map.clone();
            let model = wm_fonts_model.clone();
            let tx = wm_strip_tx.clone();
            let awz = app.as_weak();
            Rc::new(move || {
                if !armed.get() || started.get() {
                    return;
                }
                // Walk the families in the UI list's order (the model IS that order).
                let fams: Vec<(String, PathBuf, u32)> = {
                    let map = fmap.borrow();
                    model
                        .iter()
                        .filter_map(|r| {
                            map.get(r.name.as_str()).map(|(p, i)| (r.name.to_string(), p.clone(), *i))
                        })
                        .collect()
                };
                if fams.is_empty() {
                    return; // enumeration not landed yet — the tick retries
                }
                started.set(true);
                // The strips must match the PLAIN rows' Theme.text on the ACTIVE output gamut (the
                // v0.8.48 chrome-CM rule): transform the sRGB design value (#f7f7f7) exactly like
                // apply_theme_transform does — an untransformed bake would visibly mismatch the
                // un-swapped rows on the owner's custom Dell profile.
                let dst = awz.upgrade().map(|a| a.get_output_gamut()).unwrap_or(0);
                let color =
                    falcon_color::transform_rgb8([0xf7, 0xf7, 0xf7], Gamut::Srgb, Gamut::from_i32(dst));
                spawn_wm_strip_producer(genc.get(), fams, color, tx.clone());
            })
        };
        // Live-preview pipeline: a small decoded sample of a pick (decoded once when the editor opens)
        // + a dirty flag the tick checks to recomposite the watermark cheaply on each change.
        let wm_sample: Rc<RefCell<Option<WatermarkPixels>>> = Rc::new(RefCell::new(None));
        // v0.8.100 (A2 / design-sweep O15): the sample is kept in its SOURCE gamut, exactly as decoded —
        // the colour-managed bake to the live output gamut happens in the tick, so an output-gamut switch
        // (or a Custom-profile reload) re-bakes from RAM instead of re-decoding. This is the shot's source
        // gamut for the sample currently held above (`Srgb` when there is no sample; harmless — the bake
        // only runs when a sample exists).
        let wm_sample_src = Rc::new(Cell::new(Gamut::Srgb));
        // The CM identity (`support::cm_bake_key`) the wm-photo / wm-logo images were last baked under.
        // 0 = nothing baked. The tile-gen guard pattern: a mismatch against the live key re-bakes.
        let wm_photo_cm = Rc::new(Cell::new(0u64));
        let wm_preview_dirty = Rc::new(Cell::new(false));
        // v0.3.60: last-seen content signature of the watermark raster, so the overlay Image is rebuilt
        // only when the logo/text actually changes (not on every position drag).
        let wm_logo_sig = Rc::new(Cell::new(0u64));
        // N20: the sheet-open sample decode runs OFF-THREAD (a 45 MP PNG/TIFF has no scaled decode
        // path and froze the open for seconds). Worker → (request id, aspect, sample, source gamut) →
        // tick drain; `wm_sample_req` tags the latest open so a superseded decode is discarded.
        let wm_sample_slot: Arc<Mutex<Option<WmSampleDrop>>> = Arc::new(Mutex::new(None));
        let wm_sample_req = Arc::new(AtomicU64::new(0));
        // v0.8.151 (F5): …and the sheet's two COLOUR BAKES take the same road. Both were UI-thread
        // `falcon_color` transforms well above `PAR_MIN_PX`, i.e. dispatches into the process-wide
        // rayon pool that eighteen decode workers keep full — measured at 34× (354.7 ms vs 10.4 ms) for
        // the 2176 px sample and 45 ms for the logo. `Vec` because the two flavours are independently
        // keyed and can be in flight together; each publishes only if its key is still live.
        let wm_bake_slot: Arc<Mutex<Vec<WmBake>>> = Arc::new(Mutex::new(Vec::new()));
        // v0.8.153 (skeptic A / Y9): …and one bake per flavour in flight — see `WmBakeInflight`.
        let wm_bake_inflight: Arc<WmBakeInflight> = Arc::new(WmBakeInflight::default());
        // v0.8.151 (F5): the watermark LOGO LOAD (a PNG decode + an sRGB conversion inside
        // `load_watermark_png_srgb`) also leaves the UI thread. Three doors reached it there — a preset
        // click, the Image type chip, and the picker drain — each with its own sentence for a PNG that
        // will not load, which is what `WmLogoSource` carries through the hop.
        let wm_logo_slot: Arc<Mutex<Option<WmLogoDrop>>> = Arc::new(Mutex::new(None));
        let wm_logo_req = Arc::new(AtomicU64::new(0));
        // v0.8.187 (X12): the example-filename producer's memo — (toggle, preset index, preset name).
        // v1.0.0-rc EXPORT FORMAT (F4): …plus the three the Quality caption and the example's extension
        // read (format index, quality tier, quality custom). ONE memo for the one gated pass that
        // publishes both strings — two memos would let the caption and the filename describe two
        // different sheets for a tick.
        #[allow(clippy::type_complexity)]
        let wm_example_key_t: Rc<RefCell<(bool, i32, String, i32, i32, i32)>> =
            Rc::new(RefCell::new((false, -2, String::new(), -1, -1, -1)));
        Self {
            export_snapshot,
            export_image_path,
            wm_cache,
            ui_font,
            font_map,
            export_presets,
            wm_preset_model,
            wm_tips_model,
            wm_briefs_model,
            wm_fonts_model,
            wm_font_rows,
            wm_strips_armed,
            wm_strips_started,
            wm_strip_gen,
            start_wm_strips,
            wm_sample,
            wm_sample_src,
            wm_photo_cm,
            wm_preview_dirty,
            wm_logo_sig,
            wm_sample_slot,
            wm_sample_req,
            wm_bake_slot,
            wm_bake_inflight,
            wm_logo_slot,
            wm_logo_req,
            local: Local { font_list_rx, wm_strip_rx, wm_example_key: wm_example_key_t },
        }
    }

    pub(crate) fn restore_settings(&self, app: &MainWindow, settings: &support::Settings) {
        let export_image_path = &self.export_image_path;
        let wm_cache = &self.wm_cache;
        let ui_font = &self.ui_font;
        let font_map = &self.font_map;
        let export_presets = &self.export_presets;
        let wm_preset_model = &self.wm_preset_model;
        let wm_tips_model = &self.wm_tips_model;
        let wm_briefs_model = &self.wm_briefs_model;
        *export_image_path.borrow_mut() = settings.wm_image_path.clone();
        if !settings.wm_image_path.is_empty() {
            let p = PathBuf::from(&settings.wm_image_path);
            match load_wm_logo(&p) {
                Ok((rgba, w, h)) => {
                    *wm_cache.borrow_mut() = Some((rgba, w, h));
                    let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                    app.set_wm_image_name(name.into());
                }
                Err(e) => log_event(&format!("watermark: could not reload {} ({e})", p.display())),
            }
        }
        // last-used Text watermark → re-raster it so the live preview is populated on open
        if settings.wm_type == 2 && !settings.wm_text.trim().is_empty() {
            raster_text_watermark(app, ui_font, font_map, wm_cache);
        }
        *export_presets.borrow_mut() = settings.watermark_presets.clone();
        publish_presets(wm_preset_model, wm_tips_model, wm_briefs_model, &export_presets.borrow());
        app.set_wm_preset_names(wm_preset_model.clone().into());
        app.set_wm_preset_tips(wm_tips_model.clone().into()); // v0.8.154 (A7)
        app.set_wm_preset_briefs(wm_briefs_model.clone().into()); // queue 34 (§1.D)
    }

    fn drain_logo(&self, app: &MainWindow) {
        let wm_logo_slot_t = &self.wm_logo_slot;
        let wm_logo_req_t = &self.wm_logo_req;
        let wm_cache_t = &self.wm_cache;
        let export_image_path_t = &self.export_image_path;
        let wm_preview_dirty_t = &self.wm_preview_dirty;
        // v0.8.151 (F5): land an off-thread watermark-logo load. Only the LATEST request is
        // accepted — a preset click during a picker's decode supersedes it, exactly as a re-opened
        // export sheet supersedes an in-flight sample decode.
        if let Some((req, src, path, res)) =
            wm_logo_slot_t.try_lock().ok().and_then(|mut g| g.take())
        {
            if req == wm_logo_req_t.load(Ordering::Relaxed) {
                match res {
                    Ok((rgba, w, h)) => {
                        *wm_cache_t.borrow_mut() = Some((rgba, w, h));
                        let name =
                            path.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                        app.set_wm_image_name(name.into());
                        if src == WmLogoSource::Picker {
                            // The picker's two extra effects, still gated on SUCCESS: remember the
                            // file, and switch the sheet to Image.
                            *export_image_path_t.borrow_mut() = path.display().to_string();
                            app.set_wm_type(1);
                            log_event(&format!("watermark: loaded {}", path.display()));
                        }
                    }
                    Err(e) => {
                        // v0.8.153 (skeptic A / Y3): the failure is SAID, not acted on. F5 added a
                        // `*wm_cache_t.borrow_mut() = None` here and it made the preview and the
                        // export disagree: v0.8.150's picker arm left the previously loaded logo in
                        // place when a newly picked PNG would not decode, so the sheet and the
                        // written file both kept using it. Clearing it means the SHEET shows no mark
                        // while the export still ships the old one — the two halves of the same
                        // recipe telling the user different things. The other two doors
                        // (Preset/TypeSwitch) clear the cache when they ARM their request, which is
                        // deliberate and unaffected: for them "no logo yet" is the truth.
                        app.set_wm_image_name(wm_logo_fail_name(src).into());
                        log_event(&wm_logo_fail_log(src, &path, &e));
                    }
                }
                wm_preview_dirty_t.set(true);
            }
        }
    }

    // installed-font picker: the enumeration result (one-shot, off-thread) fills these in the tick
    // v0.8.90: typeface-preview strips — landing map + stream + the lazy-start retry into the tick
    fn drain_font_picker(&self) {
        let font_list_rx = &self.local.font_list_rx;
        let wm_strip_rx = &self.local.wm_strip_rx;
        let font_map_t = &self.font_map;
        let wm_fonts_model_t = &self.wm_fonts_model;
        let wm_font_rows_t = &self.wm_font_rows;
        let wm_strip_gen_t = &self.wm_strip_gen;
        let start_wm_strips_t = &self.start_wm_strips;
        drain_fonts(font_list_rx, font_map_t, wm_fonts_model_t, wm_font_rows_t);
        // v0.8.90: land streamed typeface-preview strips + retry the lazy producer start (a
        // two-Cell early-out when idle — it only ever RUNS once per gamut generation, when the
        // sheet has been opened and the enumeration has landed).
        drain_wm_strips(wm_strip_rx, wm_strip_gen_t.get(), wm_font_rows_t, wm_fonts_model_t);
        start_wm_strips_t();
    }

    fn refresh_preview(&self, app: &MainWindow) {
        let wm_sample_t = &self.wm_sample;
        let wm_sample_src_t = &self.wm_sample_src;
        let wm_photo_cm_t = &self.wm_photo_cm;
        let wm_sample_slot_t = &self.wm_sample_slot;
        let wm_sample_req_t = &self.wm_sample_req;
        let wm_cache_t = &self.wm_cache;
        let wm_preview_dirty_t = &self.wm_preview_dirty;
        let wm_logo_sig_t = &self.wm_logo_sig;
        let wm_bake_slot_t = &self.wm_bake_slot;
        let wm_bake_inflight_t = &self.wm_bake_inflight;
        // 8e) export-sheet live watermark preview (recomposite the cached sample; see the preview step below).
        step_wm_preview(
            app, wm_sample_t, wm_sample_src_t, wm_photo_cm_t, wm_sample_slot_t,
            wm_sample_req_t, wm_cache_t, wm_preview_dirty_t, wm_logo_sig_t,
            // v0.8.151 (F5): where the sheet's off-thread colour bakes land.
            wm_bake_slot_t,
            // v0.8.153 (Y9): …and the one-per-flavour dispatch gate.
            wm_bake_inflight_t,
        );
    }

    fn publish_example(&self, app: &MainWindow) {
        let wm_example_key_t = &self.local.wm_example_key;
        // ── v0.8.187 (X12): THE EXPORT'S RESULTING FILENAME, LIVE ──────────────────────────
        //
        // Published HERE rather than from the toggle's own click for the L21 reason: `sel-preset` has
        // five writers (the list rows, the pencil, save, delete, the boot seed) and
        // `wm-append-preset-name` has two (the toggle and the settings load), so a per-writer publish
        // would be seven places that must agree. One gated producer reading both is one place.
        // Memoised on (toggle, index, name) so the O(1) compose runs on an edge, never per tick, and
        // only while the sheet is open.
        //
        // v1.0.0-rc EXPORT FORMAT (F4/F2): the SAME gated pass publishes the Quality row's caption
        // and feeds the example filename its extension. Both are functions of sheet properties that
        // change only on a click, both are wanted only while the sheet is open, and both would be
        // seven-writer publishes if they were done per writer. The memo key grows the three inputs
        // the two composers actually read; a format flip is an edge on it, so the caption and the
        // `.png` in the example land in the same tick as the Seg's own highlight.
        if app.get_export_open() {
            let on = app.get_wm_append_preset_name();
            let i = app.get_sel_preset();
            let nm = if on && i >= 0 {
                slint::Model::row_data(&app.get_wm_preset_names(), i as usize)
                    .map(|n| n.to_string())
                    .unwrap_or_default()
            } else {
                String::new()
            };
            let (fmt_i, qt, qc) =
                (app.get_out_format(), app.get_out_quality_tier(), app.get_out_quality_custom());
            let key = (on, i, nm.clone(), fmt_i, qt, qc);
            if *wm_example_key_t.borrow() != key {
                *wm_example_key_t.borrow_mut() = key;
                let fmt = falcon_decode::WebFormat::from_index(fmt_i);
                let sfx = (on && !nm.trim().is_empty()).then_some(nm.as_str());
                app.set_wm_name_example(support::web_name_example(sfx, fmt).into());
                publish_out_captions(app, fmt, qt, qc);
            }
        }
    }
}

pub(crate) enum Step {
    Logo,
    Fonts,
    Preview,
    Captions,
}

pub(crate) fn frame(frame: &Frame<'_>, step: Step) {
    let state = &frame.shared.export_editor;
    match step {
        Step::Logo => state.drain_logo(frame.app),
        Step::Fonts => state.drain_font_picker(),
        Step::Preview => state.refresh_preview(frame.app),
        Step::Captions => state.publish_example(frame.app),
    }
}

impl Shared {
    pub(crate) fn cache_export_logo(&self, logo: WatermarkPixels) {
        *self.export_editor.wm_cache.borrow_mut() = Some(logo);
    }

    pub(crate) fn invalidate_watermark_font_strips_for_gamut(&self) {
        let wm_fonts_model_og = &self.export_editor.wm_fonts_model;
        let wm_strips_started_og = &self.export_editor.wm_strips_started;
        let wm_strip_gen_og = &self.export_editor.wm_strip_gen;
        // v0.8.90: the font-picker preview strips baked the OLD gamut's Theme.text — they'd
        // mismatch the freshly-transformed plain rows. Reset every landed strip to its plain name
        // (paint-only; the picker is never open during a Settings gamut switch — both are modal),
        // bump `gen` so any in-flight producer's strips are dropped at the drain, and clear
        // `started` so the tick's lazy-start retry re-renders with the new colour (only if the
        // sheet was ever opened — `armed` is untouched). The strip cache is colour-dependent, so
        // it joins the LV5 discipline here rather than silently surviving the switch.
        if wm_strips_started_og.get() {
            wm_strip_gen_og.set(wm_strip_gen_og.get() + 1);
            wm_strips_started_og.set(false);
            for i in 0..wm_fonts_model_og.row_count() {
                if let Some(mut row) = wm_fonts_model_og.row_data(i) {
                    if row.has_preview {
                        row.has_preview = false;
                        row.preview = slint::Image::default();
                        row.pw = 0.0;
                        row.ph = 0.0;
                        wm_fonts_model_og.set_row_data(i, row);
                    }
                }
            }
        }
    }

    pub(crate) fn request_picked_watermark(&self, path: PathBuf) {
        let wm_logo_req_t = &self.export_editor.wm_logo_req;
        let wm_logo_slot_t = &self.export_editor.wm_logo_slot;
        request_wm_logo(path, WmLogoSource::Picker, wm_logo_req_t, wm_logo_slot_t)
    }

    pub(crate) fn finish_picked_watermark(&self, app: &MainWindow, path: PathBuf) {
        let wm_cache = &self.export_editor.wm_cache;
        let export_image_path = &self.export_editor.export_image_path;
        if let Ok((rgba, w, h)) = load_wm_logo(&path) {
            *wm_cache.borrow_mut() = Some((rgba, w, h));
            *export_image_path.borrow_mut() = path.display().to_string();
            app.set_wm_type(1);
            log_event(&format!(
                "shutdown: keeping the watermark picked in the last frame ({})",
                path.display()
            ));
        }
    }
}

pub(crate) fn wire(app: &MainWindow, shared: &Shared) {
    let state = &shared.export_editor;
    let folder_opening::Picker { pick_tx, picker_busy, .. } = shared.folder_opening.picker();
    // Choose a watermark PNG (G7: workers run the dialog and decode; the tick caches it Rust-side).
    {
        let tx = pick_tx.clone();
        let busy = picker_busy.clone();
        app.on_choose_watermark(move || {
            if busy.get() {
                return; // a picker is already open
            }
            busy.set(true);
            let tx = tx.clone();
            std::thread::spawn(move || {
                let picked = rfd::FileDialog::new()
                    .add_filter(i18n::tr("PNG image"), &["png"])
                    .set_title(i18n::tr("Choose a watermark PNG (transparent)"))
                    .pick_file();
                let _ = tx.send((PickKind::Watermark, picked));
            });
        });
    }
    // Open the export sheet — list mode if presets exist, else jump straight into the editor
    // ("create your first preset"); decode a sample of the current shot for the live preview.
    {
        let shots_oe = shared.photos.shots.clone();
        let cur_oe = shared.photos.current.clone();
        let sample_oe = state.wm_sample.clone();
        let dirty_oe = state.wm_preview_dirty.clone();
        let presets_oe = state.export_presets.clone();
        let slot_oe = state.wm_sample_slot.clone();
        let req_oe = state.wm_sample_req.clone();
        let review_oe = shared.photos.review.clone(); // v0.8.154 (A8, ruling Q26): the preview samples a PICK
        // v0.8.181 (pre-merge review): …and it asks the EXPORTER's own question to find it — the
        // filter category, the displayed feed and the reject toggle, exactly the three inputs
        // `on_export_web` composes its index vector from.
        let fm_oe = shared.review_selection.filter_mode.clone();
        let order_oe = shared.clone();
        let awz_oe = app.as_weak();
        // N20: decode the preview sample OFF-THREAD at the requested long side. This was a
        // synchronous decode_source_scaled on the UI thread — near-free for JPEG (DCT scaling),
        // but a 45 MP PNG/TIFF/HEIC has no scaled decode path (full decode + resize) and froze
        // the sheet-open for seconds. The sheet opens instantly with an empty preview; the tick
        // (step_wm_preview) drains the result — only the LATEST request is accepted. Shared by
        // open-export (720 px) and the W3b large view (2176 px open / 720 px on minimise).
        let request_sample = std::rc::Rc::new(move |px: u32| {
            let snap = shots_oe.lock().unwrap_or_else(|e| e.into_inner()).clone();
            // ── v0.8.154 (A8, OWNER RULING Q26): SAMPLE THE PHOTOGRAPH THE BATCH STARTS WITH ─────
            // This preview used to decode `shots[current]` — the shot on the stage behind the
            // sheet, which need not be in the export at all. That matters beyond tidiness: the
            // mark's SIZE is a fraction of the output long edge and its position is fractional, so
            // a mark tuned on a portrait current shot lands somewhere else on landscape targets.
            // Sampling the first photo the batch will actually process makes the preview a preview.
            //
            // v0.8.181 (pre-merge review): AND IT ASKS THE EXPORTER, rather than re-deriving the
            // answer. A8 implemented the ruling as a raw-index walk for `MARK_FLAG` — the rule
            // `export_web_run` used at the time — but v0.8.130 (W2-1) had already retargeted the
            // exporter onto the adapting column's DISPLAYED feed, so the two have disagreed on every
            // category since: any Review-panel filter, any non-raw feed order, and the preview was
            // tuned on a photograph the export never touches. Both now call
            // `support::out_export_target_list` and the preview takes its FIRST element.
            //
            // THE FALLBACK, corrected. The old comment here claimed the exporter was "hard-wired to
            // MARK_FLAG" and that Rejects mode therefore exported the flagged set behind the user's
            // back. It does not: `out_col1_targets(2)` is false, so in Rejects mode the exporter's
            // index vector is EMPTY and the run exports nothing. The Review panel's Export button is
            // gated `count-out-col1 > 0`, a count that follows the panel's filter, so it can still
            // be live there — that mismatch is recorded for the architect and is NOT invented UI
            // here. What this site owes is a preview when the list is empty for any reason, and the
            // honest source for that is the shot on the stage, as before.
            // 2026-10-28 (the cloud-only round, owner answer 9): …the first one whose file is on this
            // device (asked fresh, metadata only, stopping at the first), else the photo on screen:
            // opening the sheet must not download a photo the export has not asked about yet.
            // Over the Library the sheet samples the Library's set, by the same rule (`library_export::sample_shot`).
            let library = awz_oe.upgrade().filter(|a| a.get_library_mounted()).map(|a| {
                order_oe.library.roll.try_borrow().ok().and_then(|roll| {
                    crate::library_export::sample_shot(&roll, fm_oe.get(), a.get_include_rejects())
                })
            });
            let c = if library.is_some() { 0 } else {
                let mv = review_oe.marks();
                let targets: Vec<usize> = awz_oe
                    .upgrade()
                    .map(|a| {
                        support::out_export_target_list(
                            fm_oe.get(),
                            order_oe.displayed_order(&a, true),
                            &mv,
                            a.get_include_rejects(),
                        )
                    })
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|&i| i < snap.len())
                    .collect();
                support::wm_sample_index(&targets, *cur_oe.borrow(), |i| {
                    support::read_file(&snap[i], support::ReadTier::Thumb)
                        .is_some_and(|(_, p)| falcon_decode::file_is_cloud_placeholder(p))
                })
            };
            let req = req_oe.fetch_add(1, Ordering::Relaxed) + 1;
            *sample_oe.borrow_mut() = None; // don't show a stale-res preview while decoding
            dirty_oe.set(true);
            let shot = match library {
                Some(shot) => shot,
                None => snap.get(c).cloned(),
            };
            if let Some(shot) = shot {
                let slot = slot_oe.clone();
                std::thread::spawn(move || {
                    // catch_unwind: a codec panic on a corrupt file must not kill the decode —
                    // the preview just stays empty (same as a decode error).
                    let sample = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        falcon_decode::decode_source_scaled(&shot, px)
                    })) {
                        Ok(Ok((rgb, w, h))) => Some((rgb, w, h)),
                        Ok(Err(e)) => {
                            log_event(&format!("watermark preview: sample decode failed ({e})"));
                            None
                        }
                        Err(_) => {
                            log_event("watermark preview: sample decode panicked — skipped");
                            None
                        }
                    };
                    // v0.8.100 (A2): the sample's SOURCE gamut, read off the file's embedded profile
                    // by the SAME reader the stage's CM pass uses (main.rs `try_shot_source_gamut`), on
                    // this worker thread. v0.8.104 (Round-A C1): the tick then bakes it in TWO hops,
                    // source → sRGB → live output gamut, so the sheet soft-proofs the ./export
                    // DELIVERABLE (which A1 made unconditionally sRGB) rather than mirroring the
                    // stage. (A2's comment here used to call this "the one surface showing
                    // untransformed pixels"; the thumb tier was the other one — fixed in C2.)
                    let Ok(src) = falcon_decode::try_shot_source_gamut(&shot) else { return; };
                    // photo aspect → maps the preview drag onto the contained photo, not the bars
                    let aspect =
                        sample.as_ref().map(|(_, w, h)| *w as f32 / (*h).max(1) as f32).unwrap_or(1.0);
                    // v0.8.181 (pre-merge review): the newest payload wins the slot even when the
                    // workers finish out of order — see `support::install_latest_drop`. The drain's
                    // preview drain's id check is the OTHER half of the rule and neither half is enough alone:
                    // without this one, a slow older decode overwrote the fresh preview and the
                    // drain then discarded it by id, leaving the sheet showing nothing at all.
                    if let Some(held) =
                        support::install_latest_drop(&slot, req, (req, aspect, sample, src), |d| d.0)
                    {
                        log_event(&format!(
                            "watermark preview: sample #{req} discarded on arrival — request #{held} \
                             is already waiting"
                        ));
                    }
                });
            }
        });
        let rs = request_sample.clone();
        let awz = app.as_weak();
        let strips_armed_oe = state.wm_strips_armed.clone();
        let start_strips_oe = state.start_wm_strips.clone();
        let snap_oe = state.export_snapshot.clone(); // v0.8.120 (O10)
        let photo_gate = app.as_weak();
        app.on_open_export(move || {
            let _t = crate::late_frames::callback("export_open");
            if photo_gate.upgrade().is_some_and(|a| a.get_opening_photo()) { return; }
            if let Some(a) = awz.upgrade() {
                let has = !presets_oe.borrow().is_empty();
                // v0.8.120 (O10): a fresh sheet is a fresh editing session. Belt-and-braces — every
                // editor exit consumes the snapshot already — but it also makes the FIRST-RUN path
                // below correct when `export-mode` is ALREADY 1 (a previous no-preset session left
                // it there), where Slint's `changed export-mode` cannot fire.
                *snap_oe.borrow_mut() = None;
                a.set_export_open(true);
                a.set_export_mode(if has { 0 } else { 1 });
                a.set_sel_preset(if has { 0 } else { -1 });
                a.set_wm_large(false); // the large view never survives a re-open
                if has {
                    a.invoke_apply_preset(0); // make the auto-selected preset the active config
                } else {
                    a.invoke_export_editor_open(); // straight into the editor (no presets yet)
                }
            }
            // v0.8.90: FIRST sheet-open arms the font-picker preview producer (lazy — never runs
            // for users who never open this sheet); the start no-ops on later opens (`started`),
            // so a second open costs nothing — the strips live in the model for the process life.
            strips_armed_oe.set(true);
            start_strips_oe();
            rs(720);
        });
        let rs = request_sample.clone();
        app.on_wm_request_sample(move |px| rs(px.clamp(240, 4096) as u32));
    }
    // A watermark/output setting changed → mark the preview dirty (recomputed in the tick).
    {
        let dirty_wc = state.wm_preview_dirty.clone();
        app.on_wm_changed(move || dirty_wc.set(true));
    }
    {
        // Export output long edge, custom px (the Size CustomSeg). 512..16384 covers thumbnail-web
        // through the res-limit ceiling; out_long is already a raw px field so it persists + rides
        // presets with no schema change.
        let awz = app.as_weak();
        app.on_set_outlong_custom(move |t| {
            if let (Ok(v), Some(a)) = (t.trim().parse::<f32>(), awz.upgrade()) {
                if v.is_finite() && v > 0.0 {
                    a.set_out_long((v.round() as i32).clamp(512, 16384));
                }
            }
        });
    }
    {
        let dirty_cu = state.wm_preview_dirty.clone();
        let awz = app.as_weak();
        app.on_set_wm_custom(move |which, t| {
            if let (Ok(v), Some(a)) = (t.trim().trim_end_matches('%').trim().parse::<f32>(), awz.upgrade()) {
                if !v.is_finite() {
                    return;
                }
                let v = v.round() as i32;
                // Typing 0 CLEARS the override back to tier mode (the natural "reset" gesture) —
                // clamping it to the floor would set a harsher override instead (audit fix).
                let (o, s, q) = match which {
                    0 => (if v == 0 { 0 } else { v.clamp(10, 100) }, -9999, -9999),
                    1 => (-9999, if v == 0 { 0 } else { v.clamp(5, 60) }, -9999),
                    _ => (-9999, -9999, if v == 0 { 0 } else { v.clamp(50, 100) }),
                };
                if o != -9999 { a.set_wm_opacity_pct(o); }
                if s != -9999 { a.set_wm_size_pct(s); }
                if q != -9999 { a.set_out_quality_custom(q); }
                if which != 2 {
                    dirty_cu.set(true); // opacity/size change the stamp → re-composite the preview
                }
            }
        });
    }
    // Switch watermark type (None / Image / Text) → rebuild the logo cache for the new type so
    // the preview + export always reflect the active source (not whatever was cached before).
    {
        let wm_cache_st = state.wm_cache.clone();
        let font_st = state.ui_font.clone();
        let fmap_st = state.font_map.clone();
        let path_st = state.export_image_path.clone();
        let dirty_st = state.wm_preview_dirty.clone();
        let lreq_st = state.wm_logo_req.clone();
        let lslot_st = state.wm_logo_slot.clone();
        let awz = app.as_weak();
        app.on_set_wm_type(move |t| {
            if let Some(a) = awz.upgrade() {
                a.set_wm_type(t);
                match t {
                    1 => {
                        // re-load the last-chosen PNG (if any) so Image always shows its own logo.
                        // v0.8.151 (F5): off-thread — the decode + sRGB conversion inside
                        // `load_watermark_png_srgb` ran here, on a chip click, on the UI thread.
                        *wm_cache_st.borrow_mut() = None;
                        let p = path_st.borrow().clone();
                        if p.is_empty() {
                            a.set_wm_image_name("".into());
                        } else {
                            let name = Path::new(&p).file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                            a.set_wm_image_name(name.into());
                            request_wm_logo(
                                PathBuf::from(&p),
                                WmLogoSource::TypeSwitch,
                                &lreq_st,
                                &lslot_st,
                            );
                        }
                    }
                    2 => raster_text_watermark(&a, &font_st, &fmap_st, &wm_cache_st),
                    _ => {
                        *wm_cache_st.borrow_mut() = None;
                        a.set_wm_image_name("".into());
                    }
                }
                dirty_st.set(true);
            }
        });
    }
    // Text content / colour changed → re-raster the Text logo into the cache.
    {
        let wm_cache_tc = state.wm_cache.clone();
        let font_tc = state.ui_font.clone();
        let fmap_tc = state.font_map.clone();
        let dirty_tc = state.wm_preview_dirty.clone();
        let awz = app.as_weak();
        app.on_wm_text_changed(move || {
            if let Some(a) = awz.upgrade() {
                raster_text_watermark(&a, &font_tc, &fmap_tc, &wm_cache_tc);
            }
            dirty_tc.set(true);
        });
    }
    // Pick a font family → remember it, drop the cached font (so the new family loads), re-raster.
    {
        let wm_cache_sf = state.wm_cache.clone();
        let font_sf = state.ui_font.clone();
        let fmap_sf = state.font_map.clone();
        let dirty_sf = state.wm_preview_dirty.clone();
        let awz = app.as_weak();
        app.on_set_wm_font(move |fam| {
            if let Some(a) = awz.upgrade() {
                a.set_wm_font(fam);
                *font_sf.borrow_mut() = None; // force reload of the newly-selected family
                if a.get_wm_type() == 2 {
                    raster_text_watermark(&a, &font_sf, &fmap_sf, &wm_cache_sf);
                }
                dirty_sf.set(true);
            }
        });
    }
    // Start a fresh custom preset → editor mode.
    {
        let dirty_np = state.wm_preview_dirty.clone();
        let awz = app.as_weak();
        app.on_new_preset(move || {
            if let Some(a) = awz.upgrade() {
                a.set_export_mode(1);
            }
            dirty_np.set(true);
        });
    }
    // Apply a saved preset → load its fields (and logo) into the sheet.
    {
        let presets_ap = state.export_presets.clone();
        let wm_cache_ap = state.wm_cache.clone();
        let font_ap = state.ui_font.clone();
        let fmap_ap = state.font_map.clone();
        let path_ap = state.export_image_path.clone();
        let dirty_ap = state.wm_preview_dirty.clone();
        let lreq_ap = state.wm_logo_req.clone();
        let lslot_ap = state.wm_logo_slot.clone();
        let awz = app.as_weak();
        app.on_apply_preset(move |i| {
            let p = presets_ap.borrow().get(i as usize).cloned();
            if let (Some(p), Some(a)) = (p, awz.upgrade()) {
                apply_wm_recipe(
                    &a, &p, &font_ap, &fmap_ap, &wm_cache_ap, &path_ap, &dirty_ap, &lreq_ap,
                    &lslot_ap,
                );
            }
        });
        // ── v0.8.120 (design-sweep O10): the preset editor's staged-edit bracket ──
        // The editor has no draft copy — the pencil applies the preset and every control writes the
        // LIVE wm-*/out-* state — so "Cancel" could only ever mean "keep the edits". The list then
        // returned showing "Instagram ✓" in accent while Export would write 300 files at
        // Full-size/q97 instead of the preset's 2048/q80, with nothing on screen saying so before or
        // after (L17: a control's label is a contract).
        //
        // OPEN snapshots the whole live recipe PLUS `sel-preset` (the ✓ is part of the state the
        // sheet displays — restoring the recipe while leaving the tick on the pencil-clicked preset
        // would be the same lie one step smaller). It is IDEMPOTENT: the pencil calls it before
        // `apply-preset`, and Slint's `changed export-mode` then calls it again after — the second
        // call must not overwrite the pre-edit state with the applied one.
        {
            let snap_eo = state.export_snapshot.clone();
            let path_eo = state.export_image_path.clone();
            let awz = app.as_weak();
            app.on_export_editor_open(move || {
                let Some(a) = awz.upgrade() else { return };
                if snap_eo.borrow().is_some() {
                    return; // already armed for this editing session
                }
                *snap_eo.borrow_mut() =
                    Some((wm_recipe_from_app(&a, &path_eo.borrow()), a.get_sel_preset()));
            });
        }
        // CANCEL restores it and returns to the list (or closes the sheet when there are no presets
        // to return to) — the SAME body the Cancel button, Esc-in-the-editor, the sheet's × and a
        // folder switch under the sheet (`invalidate_sheet`) all run, so the editor has exactly two
        // exit semantics: commit (Save) or revert (L18).
        {
            let snap_ec = state.export_snapshot.clone();
            let presets_ec = state.export_presets.clone();
            let wm_cache_ec = state.wm_cache.clone();
            let font_ec = state.ui_font.clone();
            let fmap_ec = state.font_map.clone();
            let path_ec = state.export_image_path.clone();
            let dirty_ec = state.wm_preview_dirty.clone();
            let lreq_ec = state.wm_logo_req.clone();
            let lslot_ec = state.wm_logo_slot.clone();
            let awz = app.as_weak();
            app.on_export_editor_cancel(move || {
                let Some(a) = awz.upgrade() else { return };
                if let Some((p, sel)) = snap_ec.borrow_mut().take() {
                    apply_wm_recipe(
                        &a, &p, &font_ec, &fmap_ec, &wm_cache_ec, &path_ec, &dirty_ec, &lreq_ec,
                        &lslot_ec,
                    );
                    a.set_sel_preset(sel);
                }
                a.set_wm_preset_name("".into());
                a.set_wm_edit_orig("".into());
                if presets_ec.borrow().is_empty() {
                    a.set_export_open(false);
                } else {
                    a.set_export_mode(0);
                }
            });
        }
    }
    // v0.8.119 (design-sweep O11): the preset-name field's TRIMMED emptiness, published for the
    // "Save preset" button's `enabled`. Slint has no trim and a whitespace-only name passes its
    // `!= ""`, so the check runs here; the Slint `changed wm-preset-name` observer that calls this
    // is on the property's owner, which makes it total (typing, the pencil pre-fill, Cancel, Save).
    // The `name.trim().is_empty()` guard inside on_save_preset below STAYS — this makes the dead
    // state visible instead of discovered by clicking; it does not replace the backstop.
    {
        let awz = app.as_weak();
        app.on_wm_name_changed(move |name| {
            if let Some(a) = awz.upgrade() {
                a.set_wm_name_ok(support::preset_name_ok(&name));
                // v0.8.187 (X9): the REASON, from the same chokepoint and the same predicate's
                // rules, so the greying and the sentence explaining it cannot drift apart.
                a.set_wm_name_problem(support::preset_name_problem(&name).into());
            }
        });
    }
    // Save the current settings as a named preset → switch to list mode with it selected.
    {
        let presets_sp = state.export_presets.clone();
        let model_sp = state.wm_preset_model.clone();
        let tips_sp = state.wm_tips_model.clone(); // v0.8.154 (A7)
        let briefs_sp = state.wm_briefs_model.clone(); // queue 34 (1.D)
        let path_sp = state.export_image_path.clone();
        let snap_sp = state.export_snapshot.clone(); // v0.8.120 (O10): Save is the COMMIT — it consumes the snapshot
        let awz = app.as_weak();
        app.on_save_preset(move |name, orig| {
            let name = name.to_string();
            let orig = orig.to_string(); // the name being edited ("" = new preset), for a true rename (#10)
            // v0.8.119 (O11): the backstop, now sharing ONE predicate with the button's enablement.
            if !support::preset_name_ok(&name) {
                return;
            }
            if let Some(a) = awz.upgrade() {
                // v0.8.120 (O10): the COMMIT. Dropping the snapshot here is what makes Save the one
                // exit that keeps the edits — every other route runs `on_export_editor_cancel`,
                // which restores whatever is still held.
                *snap_sp.borrow_mut() = None;
                // (the recipe is read by the SAME helper the snapshot uses — one field set, so a
                // preset can never save a field the snapshot forgot to protect)
                let preset = WmPreset { name: name.clone(), ..wm_recipe_from_app(&a, &path_sp.borrow()) };
                let idx;
                {
                    let mut ps = presets_sp.borrow_mut();
                    if !orig.is_empty() && orig != name {
                        // TRUE RENAME (#10): drop the original entry AND any pre-existing entry of the
                        // new name (so a rename never orphans the old one or leaves a duplicate), append.
                        ps.retain(|p| p.name != orig && p.name != name);
                        ps.push(preset);
                        idx = ps.len() - 1;
                    } else {
                        // New preset, or an in-place edit keeping the same name: upsert, keep position.
                        match ps.iter().position(|p| p.name == name) {
                            Some(j) => {
                                ps[j] = preset;
                                idx = j;
                            }
                            None => {
                                ps.push(preset);
                                idx = ps.len() - 1;
                            }
                        }
                    }
                }
                publish_presets(&model_sp, &tips_sp, &briefs_sp, &presets_sp.borrow()); // v0.8.154 (A7) + queue 34
                a.set_sel_preset(idx as i32);
                a.set_wm_edit_orig("".into()); // editing session done
                a.set_export_mode(0); // back to the list with the new preset selected
                log_event(&format!("preset: saved \"{name}\"{}", if orig.is_empty() || orig == name { String::new() } else { format!(" (renamed from \"{orig}\")") }));
            }
        });
    }

    // Delete a saved preset (after the confirm popup). Keeps the selection index valid;
    // the periodic persistence (step 11) writes the shortened list to settings.json.
    {
        let presets_dp = state.export_presets.clone();
        let model_dp = state.wm_preset_model.clone();
        let tips_dp = state.wm_tips_model.clone(); // v0.8.154 (A7)
        let briefs_dp = state.wm_briefs_model.clone(); // queue 34 (1.D)
        let awz = app.as_weak();
        app.on_delete_preset(move |i| {
            let i = i as usize;
            let removed;
            {
                let mut ps = presets_dp.borrow_mut();
                if i >= ps.len() {
                    return; // stale index (shouldn't happen — popup carries the live index)
                }
                removed = ps.remove(i).name;
            }
            if let Some(a) = awz.upgrade() {
                let n = presets_dp.borrow().len() as i32;
                publish_presets(&model_dp, &tips_dp, &briefs_dp, &presets_dp.borrow()); // v0.8.154 (A7) + queue 34
                // selection: clear if the deleted preset was selected; shift down if a
                // preset *before* it was removed; otherwise leave it (clamped to range).
                let sel = a.get_sel_preset();
                let new_sel = if sel == i as i32 {
                    -1
                } else if sel > i as i32 {
                    sel - 1
                } else {
                    sel
                };
                a.set_sel_preset(new_sel.min(n - 1));
                log_event(&format!("preset: deleted \"{removed}\""));
            }
        });
    }
}

/// v0.8.104 (Round-A C5): THE watermark-logo loader — every `wm_cache` fill goes through here.
///
/// `falcon_decode::load_watermark_png_srgb` reads the PNG's own `iCCP`/`sRGB` chunks and converts a
/// wide-gamut logo (a Figma/Sketch/Affinity/Photoshop-on-a-Mac export is routinely tagged Display
/// P3) into sRGB AT LOAD, so `wm_cache` is always the sRGB raster the ./export export stamps and the
/// preview's `Srgb → output` hop keeps its meaning. This wrapper adds the one thing the crate can't:
/// the field-log line, in the same grammar `export_web_run` logs the PHOTO's conversion, so a
/// desaturated-looking brand colour has an entry to check instead of being invisible.
pub(crate) fn load_wm_logo(path: &std::path::Path) -> Result<(Vec<u8>, u32, u32), String> {
    let (rgba, w, h, src) =
        falcon_decode::load_watermark_png_srgb(path).map_err(|e| e.to_string())?;
    if src != Gamut::Srgb {
        log_event(&format!(
            "watermark: {} is {} → converted to sRGB (the mark ships in an sRGB file)",
            path.display(),
            src.display_name()
        ));
    }
    Ok((rgba, w, h))
}

/// v0.8.151 (F5): which UI-thread door asked for a watermark logo.
///
/// The load is off-thread now, so the door's identity has to travel WITH the request: the three
/// call sites do not say the same thing when a PNG will not load, and they never did — the preset
/// arm names a missing preset file, the type chip says nothing at all (the user just switched
/// type), and the picker tells them what kind of file to pick. Carrying the source is what lets one
/// drain serve all three without any of them losing its own sentence.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum WmLogoSource {
    /// `apply_wm_recipe` — a preset was applied (a click, or the editor's revert).
    Preset,
    /// `on_set_wm_type(1)` — the Image chip, re-loading the last-chosen PNG.
    TypeSwitch,
    /// The async file picker's result, drained by the tick.
    Picker,
}

/// What the off-thread watermark-logo loader hands back: (request id, source, path, raster or why not).
pub(crate) type WmLogoDrop = (u64, WmLogoSource, PathBuf, Result<(Vec<u8>, u32, u32), String>);

/// PURE: what the sheet's image-name line says when a logo will not load, per door. Unit-tested —
/// these are the three sentences the async hop must not homogenise.
pub(crate) fn wm_logo_fail_name(src: WmLogoSource) -> &'static str {
    match src {
        WmLogoSource::Preset => i18n::tr("missing logo file"),
        // The type chip is a MODE switch, not a file action: it says nothing, exactly as it did
        // when the load was inline. A user who never picked a PNG must not be told one failed.
        WmLogoSource::TypeSwitch => "",
        WmLogoSource::Picker => i18n::tr("load failed — use an RGBA PNG"),
    }
}

/// PURE: the log line for a failed logo load, per door — same three grammars as before the hop.
pub(crate) fn wm_logo_fail_log(src: WmLogoSource, path: &Path, err: &str) -> String {
    match src {
        WmLogoSource::Preset => format!("preset: logo load failed {} ({err})", path.display()),
        WmLogoSource::TypeSwitch => format!("watermark: logo re-load failed {} ({err})", path.display()),
        WmLogoSource::Picker => format!("watermark: load FAILED {} ({err})", path.display()),
    }
}

/// v0.8.151 (F5): ask a worker for a watermark logo raster; the tick lands it.
///
/// Supersession is the `wm_sample` pattern exactly: the request id is bumped here, and the drain
/// accepts only the latest — so a preset click during a picker's decode, or two type-chip clicks in
/// a row, can never land the older raster over the newer one. A spawn failure loads INLINE, because
/// the alternative is a watermark the user asked for that never arrives.
///
/// v0.8.181 (pre-merge review): …and the OTHER half of that rule, which the drain alone cannot
/// enforce. The slot write was unconditional, so inside the one-tick window before the drain runs a
/// slow older worker could overwrite the newer raster — and the drain then refused the survivor by
/// id and left the slot empty, so the logo the user asked for simply never appeared, silently. Both
/// writes go through [`support::install_latest_drop`] now, which keeps the newest and SAYS when it
/// dropped one.
fn request_wm_logo(
    path: PathBuf,
    src: WmLogoSource,
    req_ctr: &Arc<AtomicU64>,
    slot: &Arc<Mutex<Option<WmLogoDrop>>>,
) {
    let req = req_ctr.fetch_add(1, Ordering::Relaxed) + 1;
    let slot_w = slot.clone();
    let p = path.clone();
    let spawned = std::thread::Builder::new().name("falcon-wm-logo".into()).spawn(move || {
        // catch_unwind: a codec panic on a hostile PNG must cost the logo, not the process.
        let res = match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| load_wm_logo(&p))) {
            Ok(r) => r,
            Err(_) => Err("the PNG decoder panicked".to_string()),
        };
        if let Some(held) = support::install_latest_drop(&slot_w, req, (req, src, p, res), |d| d.0) {
            log_event(&format!(
                "watermark: logo raster #{req} discarded on arrival — request #{held} is already waiting"
            ));
        }
    });
    if spawned.is_err() {
        let res = load_wm_logo(&path);
        if let Some(held) = support::install_latest_drop(slot, req, (req, src, path, res), |d| d.0) {
            log_event(&format!(
                "watermark: inline logo raster #{req} discarded — request #{held} is already waiting"
            ));
        }
    }
}

/// v0.8.120 (design-sweep O10): the LIVE export recipe, read off the sheet's own properties.
/// Extracted from `on_save_preset` so the staged-edit snapshot and a real save capture EXACTLY the
/// same set — a field either belongs to a preset in both places or in neither.
pub(crate) fn wm_recipe_from_app(a: &MainWindow, image_path: &str) -> WmPreset {
    WmPreset {
        name: String::new(), // the snapshot is nameless; a save supplies its own
        kind: a.get_wm_type(),
        image_path: image_path.to_string(),
        text: a.get_wm_text().to_string(),
        font: a.get_wm_font().to_string(),
        text_color: a.get_wm_text_color(),
        opacity_tier: a.get_wm_opacity_tier(),
        size_tier: a.get_wm_size_tier(),
        pos_x: a.get_wm_pos_x(),
        pos_y: a.get_wm_pos_y(),
        out_long: a.get_out_long(),
        quality_tier: a.get_out_quality_tier(),
        // v1.0.0-rc EXPORT FORMAT (F3): a preset is a COMPLETE recipe, and the format decides what
        // the quality tier above even means.
        format: falcon_decode::WebFormat::from_index(a.get_out_format()),
        opacity_pct: a.get_wm_opacity_pct(),
        size_pct: a.get_wm_size_pct(),
        quality_custom: a.get_out_quality_custom(),
    }
}

/// v0.8.154 (A7, owner ruling Q25): publish the saved-preset list to Slint — the row LABELS and the
/// row RECIPE TOOLTIPS, from one walk of one Vec. Two parallel `[string]` models indexed by the same
/// `i` are two chances to drift; making this the only writer of either means row `i`'s tooltip is
/// row `i`'s recipe by construction, at all three sites that can change the list (boot load, Save
/// preset, Delete preset).
///
/// queue 34 (§1.D): a THIRD model joins them — the row's chips (`PresetBrief`). It is filled in the
/// SAME walk for the same reason the tooltip is: three parallel models indexed by one `i` are three
/// chances to drift, and one writer makes drift unspellable.
pub(crate) fn publish_presets(
    names: &slint::VecModel<slint::SharedString>,
    tips: &slint::VecModel<slint::SharedString>,
    briefs: &slint::VecModel<PresetBrief>,
    presets: &[WmPreset],
) {
    names.set_vec(presets.iter().map(|p| slint::SharedString::from(p.name.as_str())).collect::<Vec<_>>());
    tips.set_vec(
        presets
            .iter()
            .map(|p| slint::SharedString::from(support::wm_preset_recipe(p).as_str()))
            .collect::<Vec<_>>(),
    );
    briefs.set_vec(presets.iter().map(support::wm_preset_brief).collect::<Vec<_>>());
}

/// F31.1: an Export sheet not yet pressed belongs to the folder it was opened over. Its Export reads the folder on
/// screen at the press (`transfers::export_web`; over the Library, `library_export::go` reads the roll, which follows the
/// opened folder), so a sheet left open across a drop or an outside open would silently export the new folder.
/// `apply_scan` calls this when another folder lands (never on a same-folder rescan or a Library move). It closes the
/// sheet the way its × does: the font picker and the delete-preset question that belong to it close, and an open
/// preset draft goes through the editor's own Cancel (`export-editor-cancel`), which reverts it. A pressed export is
/// left alone: its inputs were pinned at the press (`PendingWeb`, the Library's `Run`), and its questions were already
/// closed by `reset_transient_ui`.
pub(crate) fn invalidate_sheet(app: &MainWindow) {
    if !app.get_export_open() {
        return;
    }
    app.set_wm_font_open(false);
    app.set_wm_del_confirm(-1);
    app.set_wm_large(false);
    if app.get_export_mode() == 1 {
        app.invoke_export_editor_cancel();
    }
    app.set_export_open(false);
    log_event("export: the sheet closed because another folder opened under it; nothing exported");
}

/// v1.0.0-rc EXPORT FORMAT tail (§R-A A-Y ii) — **THE OUTPUT SECTION'S TWO COMPOSED CAPTIONS, FROM
/// ONE WRITER, AT EVERY EDGE THAT CAN SEED THEM.**
///
/// Both are `in property <string>` on the sheet with a `""` default, and the round published them
/// only from the tick's `if export-open` pass — which runs AFTER the sheet has mounted, so the
/// FIRST open of each launch rendered the Quality caption empty for up to one tick where the old
/// Slint array literal was never wrong. The fix is not a fourth publish site but a named one: this
/// helper is the only writer, and the three edges that can change what it says — the boot read,
/// `apply_wm_recipe` (the preset apply, and therefore the editor's Cancel too) and the tick's
/// memoised pass — all call it. A caption that is composed at every seed cannot be empty at paint.
pub(crate) fn publish_out_captions(
    a: &MainWindow,
    fmt: falcon_decode::WebFormat,
    quality_tier: i32,
    quality_custom: i32,
) {
    a.set_out_format_caption(support::out_format_caption(fmt).into());
    a.set_out_quality_caption(support::out_quality_caption(fmt, quality_tier, quality_custom).into());
}

/// v0.8.120 (design-sweep O10): write a recipe INTO the live sheet state — the body of
/// `on_apply_preset`, extracted verbatim so "restore the pre-edit state" and "apply preset i" are
/// literally the same code. A drifting pair here would be the O10 defect wearing a different hat.
pub(crate) fn apply_wm_recipe(
    a: &MainWindow,
    p: &WmPreset,
    font: &Rc<RefCell<Option<TextFont>>>,
    fmap: &Rc<RefCell<HashMap<String, (PathBuf, u32)>>>,
    wm_cache: &Rc<RefCell<Option<WatermarkPixels>>>,
    path: &Rc<RefCell<String>>,
    dirty: &Rc<Cell<bool>>,
    // v0.8.151 (F5): where an Image preset's PNG load is requested + landed. The load left the UI
    // thread (a full PNG decode plus a whole-buffer `transform_rgba` to sRGB), so the recipe arms
    // the request and the tick publishes the raster a frame or two later — the same shape the
    // sheet's sample decode has used since N20.
    logo_req: &Arc<AtomicU64>,
    logo_slot: &Arc<Mutex<Option<WmLogoDrop>>>,
) {
    a.set_wm_type(p.kind.clamp(0, 2));
    a.set_wm_text(p.text.as_str().into());
    a.set_wm_text_color(p.text_color.clamp(0, 2));
    a.set_wm_opacity_tier(p.opacity_tier.clamp(0, 3));
    a.set_wm_size_tier(p.size_tier.clamp(0, 3));
    // Custom values are part of the recipe too (Phase B; 0 = tier-driven).
    a.set_wm_opacity_pct(if p.opacity_pct > 0 { p.opacity_pct.clamp(10, 100) } else { 0 });
    a.set_wm_size_pct(if p.size_pct > 0 { p.size_pct.clamp(5, 60) } else { 0 });
    a.set_out_quality_custom(if p.quality_custom > 0 { p.quality_custom.clamp(50, 100) } else { 0 });
    a.set_wm_pos_x(p.pos_x.clamp(0.0, 1.0));
    a.set_wm_pos_y(p.pos_y.clamp(0.0, 1.0));
    a.set_out_long(if p.out_long > 0 { p.out_long } else { 2048 });
    a.set_out_quality_tier(p.quality_tier.clamp(0, 3));
    // v1.0.0-rc EXPORT FORMAT (F3): …and applying the preset puts its format back on the sheet. A
    // preset written before this build deserialises to `Jpeg`, which is the format it was saved
    // under, so applying an old preset changes nothing.
    a.set_out_format(p.format.index());
    // …and the two captions that describe it, seeded here so the sheet the preset opens into is
    // never showing the previous recipe's sentence (§R-A A-Y ii).
    publish_out_captions(a, p.format, p.quality_tier.clamp(0, 3), a.get_out_quality_custom());
    // Restore the preset's OWN font (#3): set the family + drop the cached font bytes so the
    // next raster reloads THIS preset's family, not whatever font happens to be in app state.
    a.set_wm_font(p.font.as_str().into());
    *font.borrow_mut() = None;
    *path.borrow_mut() = p.image_path.clone();
    // v0.8.125 (C6c / Round-B W2-4): the "font not installed" flag is RAISED only by the text
    // rasteriser, and nothing ever lowered it — so applying an Image or None preset after a text
    // one left the editor's "⚠ Not installed on this machine" line up, describing a typeface the
    // live recipe no longer uses. It self-clears on every non-text arm, in one place, so the two
    // arms below cannot forget it independently.
    if p.kind != 2 {
        a.set_wm_font_missing(false);
    }
    if p.kind == 1 && !p.image_path.is_empty() {
        // v0.8.151 (F5): the raster is asked for, not waited for. The name is set from the PATH
        // immediately — it is the one thing that needs no decode, so the sheet still labels itself
        // on the click — and `wm_cache` is cleared until the worker answers, which is what makes a
        // failed load and a slow load look the same to every later reader (including the export
        // guard, which has its own belt).
        *wm_cache.borrow_mut() = None;
        let name = Path::new(&p.image_path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("")
            .to_string();
        a.set_wm_image_name(name.into());
        request_wm_logo(PathBuf::from(&p.image_path), WmLogoSource::Preset, logo_req, logo_slot);
    } else if p.kind == 2 {
        raster_text_watermark(a, font, fmap, wm_cache);
    } else {
        *wm_cache.borrow_mut() = None;
        a.set_wm_image_name("".into());
    }
    dirty.set(true);
}

/// 0e) installed-font enumeration (one-shot, off-thread) → picker model + family→file map.
/// v0.8.90: the model rows are `WmFontRow` structs now (name + a not-yet-rendered preview slot,
/// `has_preview=false` → every row starts as its plain name), and the name→row-index map is filled
/// beside them so `drain_wm_strips` can land each preview by O(1) lookup.
pub(crate) fn drain_fonts(
    rx: &Receiver<FontListing>,
    font_map: &RefCell<HashMap<String, (PathBuf, u32)>>,
    wm_fonts_model: &slint::VecModel<WmFontRow>,
    wm_font_rows: &RefCell<HashMap<String, usize>>,
) {
    if let Ok((fams, map)) = rx.try_recv() {
        log_event(&format!("fonts: {} families enumerated for the watermark picker", fams.len()));
        *font_map.borrow_mut() = map;
        *wm_font_rows.borrow_mut() =
            fams.iter().enumerate().map(|(i, f)| (f.clone(), i)).collect();
        wm_fonts_model.set_vec(
            fams.into_iter()
                .map(|f| WmFontRow {
                    name: f.into(),
                    preview: slint::Image::default(),
                    pw: 0.0,
                    ph: 0.0,
                    has_preview: false,
                })
                .collect::<Vec<_>>(),
        );
    }
}

/// 0e-bis, v0.8.90) font-picker typeface-preview strips (streamed off the ONE lazy producer thread,
/// `spawn_wm_strip_producer`) → the matching `WmFontRow`'s preview image. `gen_now` drops a stale
/// producer's strips (output gamut switched mid-run → the text colour they baked is wrong).
/// `all_notdef` (symbol fonts — the name would render blank) never swaps: the row keeps its plain
/// name. Rows land per-family (`set_row_data`), so the open picker upgrades progressively (L15's
/// designed first-open behaviour) with zero layout shift — the swap changes paint only.
/// v0.8.91: strips arrive FIXED-HEIGHT (constant baseline) and width-capped with a baked
/// right-edge fade (render_text_strip_picker) — the zero-dim skip below is untouched: a landed
/// strip always has w>0 (trim bails on no ink) and h>0 (the fixed canvas), so it stays a purely
/// defensive guard against a malformed payload.
pub(crate) fn drain_wm_strips(
    rx: &Receiver<FontStrip>,
    gen_now: u64,
    wm_font_rows: &RefCell<HashMap<String, usize>>,
    wm_fonts_model: &slint::VecModel<WmFontRow>,
) {
    while let Ok((gen, fam, rgba, w, h, all_notdef)) = rx.try_recv() {
        if gen != gen_now || all_notdef || w == 0 || h == 0 {
            continue;
        }
        let Some(&i) = wm_font_rows.borrow().get(fam.as_str()) else { continue };
        if let Some(mut row) = wm_fonts_model.row_data(i) {
            let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, h);
            buf.make_mut_bytes().copy_from_slice(&rgba);
            row.preview = slint::Image::from_rgba8(buf); // same interpretation as the wm overlay path
            row.pw = w as f32;
            row.ph = h as f32;
            row.has_preview = true;
            wm_fonts_model.set_row_data(i, row);
        }
    }
}

/// 8e) export-sheet live watermark preview — recomposite the cached sample (decoded once) when a setting
/// changed. The decode is the only heavy part and it's already done; the ~720px composite is a few ms.
///
/// v0.8.100 (A2 / design-sweep O15): this is also where the preview's COLOUR MANAGEMENT lives. The
/// sheet's photo used to be a plain `Image::from_rgb8` blit of the raw decoded sample — the CM-BYPASS
/// trap, so on a P3 / Adobe RGB / custom-ICC output the mark was being judged against a photo more
/// saturated than the same photo on the stage. The sample is now kept in its SOURCE gamut and baked
/// here through the SAME `falcon_color` transform the stage's CPU tiers use, keyed by
/// [`support::cm_bake_key`] so a mid-sheet gamut switch (or a Custom-profile reload) re-bakes from
/// RAM — no re-decode. (A2's doc claimed this was "the one surface showing untransformed pixels";
/// v0.8.104 / C2 found the filmstrip and Selection-grid thumbs were the other one, and fixed them.)
///
/// v0.8.104 (Round-A C1): the bake is now a SOFT PROOF of the deliverable — `source → sRGB → output`
/// — not a copy of the stage. See the two-hop block below for the measured reason.
/// What the off-thread export-preview decoder hands back through `wm_sample_slot`:
/// `(request id, photo aspect, the decoded sample in its SOURCE gamut, that source gamut)`.
/// v0.8.100 (A2) added the trailing gamut — the drain bakes source→output from it.
pub(crate) type WmSampleDrop = (u64, f32, Option<(Vec<u8>, u32, u32)>, Gamut);

/// v0.8.151 (F5): what an off-thread export-sheet COLOUR BAKE hands back through `wm_bake_slot`.
///
/// Both bakes used to run on the UI thread, and both are far above `falcon_color::PAR_MIN_PX`
/// (262,144 px) — so both entered the process-wide rayon pool that eighteen decode workers keep
/// full of 48 MP transforms. The wave measured the queueing directly: a 2176 px-class
/// `transform_rgb` dispatched from a calling thread cost **354.7 ms against 10.4 ms idle — 34×** —
/// and the logo bake 45 ms. This is J4's frost-mip class, still live in the export sheet, on a
/// user-supplied image of unbounded size. `PAR_MIN_PX` is unchanged: the buffers genuinely are
/// large, and the problem was never their size, it was which thread waited for them.
///
/// Two flavours because there are two independently-keyed bakes: the sample is keyed by
/// (CM identity × which sample), the logo by its content signature. Each publishes only if the key
/// it was made for is still live, which is exactly how the sheet's off-thread sample DECODE already
/// behaves — a superseded bake is dropped and the next tick re-dispatches for the key that IS live.
pub(crate) enum WmBake {
    /// The preview SAMPLE, soft-proofed source → sRGB → output.
    Photo { cm: u64, req: u64, rgb: Vec<u8>, w: u32, h: u32 },
    /// The watermark LOGO raster, baked sRGB → output.
    Logo { sig: u64, rgba: Vec<u8>, w: u32, h: u32 },
}

/// v0.8.153 (skeptic A / Y9) — **ONE BAKE PER FLAVOUR IN FLIGHT.**
///
/// F5's key gate stops a bake being asked for TWICE for the same key; it does not stop six being
/// asked for in a row for six DIFFERENT keys. Holding an arrow key across the output-gamut chips
/// re-keys the photo on every step, and each step spawned a thread that owns a full clone of the
/// sample — at the 2176 px large view that is ~9.5 MB apiece, so a six-gamut sweep put six threads
/// and ~57 MB of transient buffers in the air (~114 MB with the drain's SharedPixelBuffer copies),
/// five of whose results the key gate then throws away on arrival.
///
/// The gate is one flag per flavour, and it changes nothing about WHAT publishes: while a bake is in
/// flight the step leaves the key UNSET (and, for the logo, re-arms `wm_preview_dirty`), so the very
/// next tick after the worker finishes re-reads the key that is live THEN and dispatches for that
/// one. Superseded intermediate keys are never computed instead of being computed and discarded.
///
/// The flag is cleared by the worker BEFORE it pushes its result, so a bake that is visible in the
/// slot is always a bake whose flavour is already free — the drain and the dispatch below it stay in
/// one tick, exactly as they were.
#[derive(Default)]
pub(crate) struct WmBakeInflight {
    pub(crate) photo: std::sync::atomic::AtomicBool,
    pub(crate) logo: std::sync::atomic::AtomicBool,
}

pub(crate) fn step_wm_preview(
    app: &MainWindow,
    wm_sample: &RefCell<Option<(Vec<u8>, u32, u32)>>,
    wm_sample_src: &Cell<Gamut>,
    wm_photo_cm: &Cell<u64>,
    wm_sample_slot: &Mutex<Option<WmSampleDrop>>,
    wm_sample_req: &AtomicU64,
    wm_cache: &RefCell<Option<(Vec<u8>, u32, u32)>>,
    wm_preview_dirty: &Cell<bool>,
    wm_logo_sig: &Cell<u64>,
    // v0.8.151 (F5): where the off-thread bakes land. `Vec`, not a single slot: the two flavours
    // are independent and can be in flight together (a gamut switch re-keys both).
    wm_bake_slot: &Arc<Mutex<Vec<WmBake>>>,
    // v0.8.153 (skeptic A / Y9): one in flight per flavour — see [`WmBakeInflight`].
    wm_bake_inflight: &Arc<WmBakeInflight>,
) {
    use std::sync::atomic::Ordering as AtomOrd;
    // N20: drain the OFF-THREAD export-preview sample. The open-export decode used to run
    // synchronously on the UI thread — near-free for JPEG (DCT scaling) but a 45 MP PNG/TIFF/HEIC
    // has no scaled decode path and froze the sheet-open for seconds. Only the LATEST request is
    // accepted (re-opening on another shot supersedes an in-flight decode).
    if let Some((req, aspect, sample, src)) = wm_sample_slot.try_lock().ok().and_then(|mut g| g.take())
    {
        if req == wm_sample_req.load(Ordering::Relaxed) {
            if sample.is_some() {
                app.set_wm_aspect(aspect);
            }
            wm_sample_src.set(src);
            *wm_sample.borrow_mut() = sample;
            wm_photo_cm.set(0); // a new sample always needs a bake (0 = nothing baked)
            wm_preview_dirty.set(true);
        }
    }
    // v0.8.100 (A2): bake the held sample whenever the CM identity moved (first bake after a decode,
    // an output-gamut switch, or a Custom-profile reload). v0.3.60: the base PHOTO stays a STATIC
    // texture — this runs once per (sample × gamut), never per drag frame; the old per-frame CPU
    // composite at 2176 px was the large-view frame-drop (user report).
    //
    // v0.8.104 (Round-A C15): gated on `export_open`. `wm-photo` is mounted ONLY under
    // `if root.export-open`, and every output-gamut switch is already the app's heaviest single
    // action (drop_developed_caches + a full re-decode) — so allocating and matrix/TRC-transforming a
    // multi-megabyte buffer on the UI thread for a closed sheet was pure added worst_tick, and its
    // output was discarded 100% of the time (re-opening the sheet re-requests the sample, which
    // resets `wm_photo_cm` to 0 above). The staleness key is what makes deferring safe: the next open
    // re-bakes by construction — that is the whole point of the `cm_bake_key`/`cs_built` pattern.
    // v0.8.151 (F5): land whatever the bake worker has finished. A bake is KEY-GATED and
    // idempotent, so a late one publishes exactly like a late sample: if the key it was made for is
    // still the live key, its pixels ARE the pixels the sheet wants; if it is not, it is dropped
    // and the dispatch below re-asks for the key that is live. `try_lock` — the UI thread never
    // blocks on a worker.
    if let Ok(mut g) = wm_bake_slot.try_lock() {
        for b in g.drain(..) {
            match b {
                WmBake::Photo { cm, req, rgb, w, h } => {
                    let fits = rgb.len() == w as usize * h as usize * 3;
                    if fits && cm == wm_photo_cm.get() && req == wm_sample_req.load(Ordering::Relaxed) {
                        let mut buf = slint::SharedPixelBuffer::<slint::Rgb8Pixel>::new(w, h);
                        buf.make_mut_bytes().copy_from_slice(&rgb);
                        app.set_wm_photo(slint::Image::from_rgb8(buf));
                    }
                }
                WmBake::Logo { sig, rgba, w, h } => {
                    let fits = rgba.len() == w as usize * h as usize * 4;
                    if fits && sig == wm_logo_sig.get() {
                        let mut buf = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(w, h);
                        buf.make_mut_bytes().copy_from_slice(&rgba);
                        app.set_wm_logo(slint::Image::from_rgba8(buf));
                    }
                }
            }
        }
    }
    let cm_now = support::cm_bake_key(app.get_output_gamut());
    // v0.8.153 (Y9): the key is left UNSET while a photo bake is in flight, so this same test
    // re-asks on the next tick against whatever key is live then — a held arrow key across the gamut
    // chips costs one thread and one pending re-evaluation, not one thread per step.
    if app.get_export_open()
        && wm_photo_cm.get() != cm_now
        && !wm_bake_inflight.photo.load(AtomOrd::Relaxed)
    {
        wm_photo_cm.set(cm_now);
        let dst = Gamut::from_i32(app.get_output_gamut());
        match wm_sample.borrow().as_ref() {
            Some((rgb, sw, sh)) => {
                // v0.8.151 (F5): the buffer is cloned HERE (one memcpy, ~9.5 MB at the 2176 px
                // large view) and transformed THERE. The clone is the honest cost of the move and
                // it is paid once per (sample × gamut), against the 354.7 ms of pool queueing it
                // replaces; the `copy_from_slice` into the SharedPixelBuffer at the drain is the
                // same copy this code always made, just on the other side of the hop.
                let (mut v, w, h) = (rgb.clone(), *sw, *sh);
                let src = wm_sample_src.get();
                let req = wm_sample_req.load(Ordering::Relaxed);
                let slot = wm_bake_slot.clone();
                let inflight = wm_bake_inflight.clone();
                wm_bake_inflight.photo.store(true, AtomOrd::Relaxed);
                let spawned = std::thread::Builder::new()
                    .name("falcon-wm-bake".into())
                    .spawn(move || {
                        // v0.8.104 (Round-A C1): TWO hops — source → sRGB → output — because this
                        // sheet previews a DELIVERABLE, not the stage. A1 made the ./export file
                        // unconditionally sRGB (`export_web_image`: convert, then tag — in the
                        // spelling each format has for it), so the single
                        // `source → output` hop A2 shipped skipped the sRGB CLIP entirely and
                        // systematically OVERSTATED the saturation of every wide-gamut pick bound
                        // for ./export. Measured divergence between what the sheet showed and how the
                        // written file actually looks on the same screen: up to Δ144/255 in the
                        // clipped channel (Adobe RGB source, [0,255,0], Adobe RGB output — where the
                        // old bake was a literal no-op). On an sRGB-class output the two chains
                        // coincide, which is exactly why this could ship unnoticed on this trunk and
                        // bite on the P3 MacBook. Both hops still run once per (sample × gamut)
                        // under the key above, so the perf contract is unchanged; the first hop is
                        // where the clip happens and the second is the ordinary display transform.
                        //
                        // v0.8.153 (skeptic A / Y1): under `catch_unwind`, the wrapper its sibling
                        // `request_wm_logo` has carried since F5. A panic on a detached worker is
                        // not free in this app: the panic HOOK runs, and the hook latches
                        // `LOG_INLINE` for the rest of the session (F2), so one hostile input would
                        // cost every later log line its place in the writer's FIFO rather than
                        // costing one preview. The sheet keeps the previous photo — the same
                        // outcome as a spawn failure below, and for the same reason.
                        let baked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            let mid = Gamut::Srgb;
                            falcon_color::transform_rgb(&mut v, src, mid);
                            falcon_color::transform_rgb(&mut v, mid, dst);
                            v
                        }));
                        // v0.8.153 (Y9): free the flavour BEFORE publishing, so a bake visible in
                        // the slot is always one the dispatch above is already free to replace.
                        inflight.photo.store(false, AtomOrd::Relaxed);
                        match baked {
                            Ok(v) => slot
                                .lock()
                                .unwrap_or_else(|p| p.into_inner())
                                .push(WmBake::Photo { cm: cm_now, req, rgb: v, w, h }),
                            Err(_) => log_event(
                                "watermark preview: the colour bake panicked — the sheet keeps the \
                                 previous photo",
                            ),
                        }
                    });
                if spawned.is_err() {
                    // v0.8.153 (Y9): nothing is in flight, so release the flavour — a machine that
                    // cannot spawn a thread must not also be left unable to ever ask again.
                    wm_bake_inflight.photo.store(false, AtomOrd::Relaxed);
                    // Fall soft AND say so. The key stays SET on purpose: clearing it would re-ask
                    // on the very next tick, and a machine that cannot spawn a thread would then be
                    // asked 62.5 times a second. The sheet keeps the previous photo and re-bakes at
                    // the next real edge — a gamut switch, or re-opening the sheet (which requests a
                    // fresh sample and resets this key to 0). It must NOT fall back to baking here:
                    // that is the 354 ms UI-thread stall this whole change exists to remove.
                    log_event("watermark preview: could not spawn the colour-bake worker — the sheet keeps the previous photo");
                }
            }
            None => app.set_wm_photo(slint::Image::default()),
        }
        if wm_sample.borrow().is_some() {
            // The logo raster is sRGB-authored too, so it re-bakes on the same edge (see the
            // signature fold below — `cm_now` is mixed in, which is what forces the rebuild).
            wm_preview_dirty.set(true);
        }
    }
    if !(app.get_export_open() && app.get_export_mode() == 1 && wm_preview_dirty.get()) {
        return;
    }
    wm_preview_dirty.set(false);
    // Rebuild the watermark OVERLAY image only when the raster actually CHANGED — a STRIDED content
    // hash (≤~4096 byte samples regardless of raster size, so O(1)-bounded per drag frame) detects a
    // new logo, a re-rastered text COLOUR/font, or a same-dimension logo swap. (v0.3.60 review: an
    // edge-bytes-only signature missed all three — the export used the new mark while the preview
    // stayed stale, because a colour change alters interior RGB but not the dims/len/corner bytes.)
    let sig = match (app.get_wm_type() != 0, wm_cache.borrow().as_ref()) {
        (true, Some((r, w, h))) => {
            // v0.8.100 (A2): the CM destination joins the content signature — the overlay is baked
            // sRGB→output like the photo below it, so a gamut switch must rebuild it even though the
            // raster bytes are unchanged. Rotated so it can't cancel a content change.
            wm_raster_sig(r, *w, *h) ^ cm_now.rotate_left(29)
        }
        _ => 0,
    };
    if sig != wm_logo_sig.get() && wm_bake_inflight.logo.load(AtomOrd::Relaxed) {
        // v0.8.153 (Y9): a logo bake is already in the air. Leave the signature UNSET and re-arm the
        // dirty flag — this whole tail is gated on it, and it has just been cleared — so the next
        // tick re-hashes the raster that is live THEN and dispatches for that one.
        wm_preview_dirty.set(true);
    } else if sig != wm_logo_sig.get() {
        wm_logo_sig.set(sig);
        match (app.get_wm_type() != 0, wm_cache.borrow().as_ref()) {
            (true, Some((r, w, h))) if *w > 0 && *h > 0 && r.len() as u64 >= *w as u64 * *h as u64 * 4 => {
                // v0.8.151 (F5): the raster is COPIED here and TRANSFORMED off-thread. `wm_cache`
                // holds the user's PNG at its native size with no cap on the path — a 2000×2000
                // logo is 15× `PAR_MIN_PX` — and the bake was measured at 45 ms of UI thread on a
                // loaded pool. The copy was already being made (into the SharedPixelBuffer); it is
                // now made into a plain `Vec` that the worker owns.
                let (mut v, w, h) = (r[..(*w as usize * *h as usize * 4)].to_vec(), *w, *h);
                let dst = Gamut::from_i32(app.get_output_gamut());
                let slot = wm_bake_slot.clone();
                let inflight = wm_bake_inflight.clone();
                wm_bake_inflight.logo.store(true, AtomOrd::Relaxed);
                let spawned = std::thread::Builder::new()
                    .name("falcon-wm-bake".into())
                    .spawn(move || {
                        // v0.8.100 (A2): the mark's colours are sRGB-authored (`wm_text_rgb`'s
                        // literals, or — since v0.8.104 / C5 — a logo PNG converted to sRGB at load
                        // by `load_watermark_png_srgb`, whatever the file's own iCCP said) and the
                        // EXPORT ships them into an sRGB file, so on screen they ride the same
                        // sRGB→output transform as the chrome and the photo underneath. Baked into
                        // the COPY only: `wm_cache` stays sRGB, because that is what the export
                        // stamps.
                        //
                        // KNOWN RESIDUAL, stated rather than papered over (v0.8.104 / C1): the
                        // COMPOSITE is not soft-proofed, only the two layers are. The file blends an
                        // sRGB mark over sRGB pixels and is then displayed through one transform T;
                        // this preview blends T(mark) over T(photo) in the Slint compositor. T is
                        // non-linear, so for a SEMI-TRANSPARENT mark
                        // `T(blend(p, m, a)) != blend(T(p), T(m), a)` — the two differ by a few
                        // levels in the blended band. At opacity 1.0 (and where the mark is fully
                        // transparent) they are identical, and both layers are individually exact.
                        // Closing it would mean compositing the mark into the sample Rust-side
                        // before the second hop, i.e. giving up the static-texture /
                        // no-per-drag-frame-work contract the large view depends on.
                        //
                        // v0.8.153 (skeptic A / Y1): `catch_unwind`, exactly as on the photo bake
                        // above and on `request_wm_logo` — and this is the worker that touches a
                        // USER-SUPPLIED PNG's pixels, so it is the one with an input a stranger
                        // chose. A panic here must cost this mark, not the session's logging
                        // posture.
                        let baked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            falcon_color::transform_rgba(&mut v, Gamut::Srgb, dst);
                            v
                        }));
                        inflight.logo.store(false, AtomOrd::Relaxed); // v0.8.153 (Y9), as above
                        match baked {
                            Ok(v) => slot
                                .lock()
                                .unwrap_or_else(|p| p.into_inner())
                                .push(WmBake::Logo { sig, rgba: v, w, h }),
                            Err(_) => log_event(
                                "watermark preview: the logo bake panicked — the sheet keeps the \
                                 previous mark",
                            ),
                        }
                    });
                if spawned.is_err() {
                    wm_bake_inflight.logo.store(false, AtomOrd::Relaxed); // v0.8.153 (Y9), as above
                    // Same reasoning as the photo bake: the signature stays SET, so this does not
                    // become a per-dirty-edge retry on a machine that cannot spawn threads. The
                    // sheet keeps the previous mark until the raster genuinely changes again.
                    log_event("watermark preview: could not spawn the logo-bake worker — the sheet keeps the previous mark");
                }
            }
            _ => app.set_wm_logo(slint::Image::default()),
        }
    }
    // Per-frame CHEAP: recompute the watermark's rect (box + overlay share it) + opacity from the
    // live position/size — pure arithmetic, NO pixels touched (rgba: Vec::new() — watermark_rect
    // reads only w/h/scale/pos). Same math the export stamp uses, so the preview matches the output.
    if let Some((_, sw, sh)) = wm_sample.borrow().as_ref() {
        let wm = if app.get_wm_type() != 0 {
            wm_cache.borrow().as_ref().map(|(_lrgba, lw, lh)| falcon_decode::Watermark {
                rgba: Vec::new(), // unused by watermark_rect; do NOT clone the multi-MB raster per frame
                w: *lw,
                h: *lh,
                scale: eff_pct(app.get_wm_size_pct(), &WM_SIZE_TIERS, app.get_wm_size_tier()) as f32 / 100.0,
                opacity: eff_pct(app.get_wm_opacity_pct(), &WM_OPACITY_TIERS, app.get_wm_opacity_tier()) as f32 / 100.0,
                pos_x: app.get_wm_pos_x(),
                pos_y: app.get_wm_pos_y(),
            })
        } else {
            None
        };
        match &wm {
            Some(wm) if wm.w > 0 && wm.h > 0 => {
                let (ox, oy, lw, lh) = falcon_decode::watermark_rect(*sw, *sh, wm);
                app.set_wm_box_x(ox as f32 / *sw as f32);
                app.set_wm_box_y(oy as f32 / *sh as f32);
                // Clamped fractions drive the accent OUTLINE (kept within the image). The overlay
                // Image uses the UNCLAMPED logo fractions so a watermark larger than the image in
                // one axis is CROPPED at the image edge (via the clip container) like the export
                // stamp does — not squished by image-fit:fill (v0.3.60 review).
                app.set_wm_box_w((lw as f32 / *sw as f32).min(1.0));
                app.set_wm_box_h((lh as f32 / *sh as f32).min(1.0));
                app.set_wm_logo_w(lw as f32 / *sw as f32);
                app.set_wm_logo_h(lh as f32 / *sh as f32);
                app.set_wm_logo_op(wm.opacity);
                app.set_wm_box_show(true);
            }
            _ => app.set_wm_box_show(false),
        }
    } else {
        // No live sample (a failed/absent decode): hide the overlay so a stale logo from a prior
        // shot can't float over the blank base (v0.3.60 review — wm_box_show was left stale-true).
        app.set_wm_box_show(false);
    }
}

/// ── v0.8.187 (Y5): THE WATERMARK RASTER'S STRIDED CONTENT HASH, AND WHY THE STRIDE IS ODD ────────
///
/// A bounded (~4096-sample) FNV-1a over an RGBA8 raster plus its dims and length. It exists so the
/// preview overlay is rebuilt when the mark actually CHANGED — a new logo, a re-rastered text
/// colour or font, a same-dimension logo swap — and not on every drag frame (v0.3.60's review: an
/// edge-bytes-only signature missed all three, because a colour change moves interior RGB and
/// nothing else).
///
/// THE `| 1`. The stride is `len / 4096`, and the buffer is RGBA — four bytes per pixel — so the
/// samples land on `i % 4` of the stride's own residue class. On a POWER-OF-TWO raster (a 512×512
/// or 1024×1024 logo PNG, the ordinary case for an exported mark) `len` is a multiple of 4096 and
/// the stride is a multiple of 4, which means EVERY sample is the same channel: byte 0, i.e. R.
/// A recolour that moves only G and B — a red mark turned yellow, a white mark turned cyan, an
/// alpha-only opacity re-raster — then hashes identically, the signature does not move, and the
/// sheet previews the OLD mark while the export ships the new one: the exact defect v0.3.60 fixed,
/// re-opened by an arithmetic accident. Forcing the stride odd makes it co-prime with 4, so the
/// walk visits all four channels in rotation on every raster size.
///
/// The odd stride is never larger than the even one it replaces by more than 1, so the sample bound
/// is unchanged in practice (a `| 1` on a stride of 2N gives 2N+1 — fewer samples, not more).
///
/// FALSIFIER (L28): drop the `| 1` and
/// `the_watermark_signature_sees_a_green_only_recolour` reddens on the power-of-two row.
pub(crate) fn wm_raster_sig(r: &[u8], w: u32, h: u32) -> u64 {
    let n = r.len();
    let stride = (n / 4096).max(1) | 1; // v0.8.187 (Y5): co-prime with the 4-byte pixel
    let mut hash = 0xcbf29ce484222325u64; // FNV-1a offset basis
    let mut i = 0;
    while i < n {
        hash = (hash ^ r[i] as u64).wrapping_mul(0x100000001b3);
        i += stride;
    }
    hash ^ (w as u64) ^ ((h as u64) << 16) ^ ((n as u64) << 1)
}

#[cfg(test)]
#[path = "export_editor_tests.rs"]
mod tests;
