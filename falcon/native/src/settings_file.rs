//! `Settings`, the settings file (`settings.json` in the config folder): its fields and defaults, loading, normalising
//! and migrating it, and saving it (`save_settings`, the `SettingsSaves` queue, `settings_payload`). Also the key
//! binding rows, labels and refusals, the resume and last-folder memory, the version and update prompts, and
//! `build_settings`, which collects the live state into a `Settings` for a save.
use super::*;
use crate::roll_layout::CellSize;

/// Persisted user settings (`settings.json` in [`config_dir`]: `%LOCALAPPDATA%\Falcon` on Windows). `#[serde(default)]`
/// so old/partial files load cleanly and new fields pick up their default.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
#[serde(default)]
pub(crate) struct Settings {
    pub(crate) scrub_fps: f32,
    pub(crate) wheel_nav: bool,
    pub(crate) same_key_clear: bool, // v0.8.37 (FIX B): press the shot's CURRENT rating key again to clear it to 0 (keyboard dispatch only). Default ON; live-flip
    pub(crate) scrub_wait_cache: bool, // G5: opt-in cache-aware scrub backpressure
    pub(crate) async_blur: bool, // B1 (v0.7.6): frosted-blur mip in the decode pool (default on) vs upload thread
    pub(crate) ram_l2: bool, // v0.7.7 (§57): RAM keep-alive cache for fast frames (default on) — no frame re-decodes while it fits
    pub(crate) detail_sched: bool, // v0.7.9 (§60): browse-priority detail scheduling — velocity-gated burst (Lever 2) + fast-lane upload priority (Lever 1); default on
    pub(crate) frost_thumb: bool, // A3 (§61): source the frosted-blur mip from the 256 px thumbnail (default on) — a fast decode then skips the ~44.8 MB per-frame downscale; a miss falls back to the frame
    /// v0.8.130 (W2-2, owner ruling Q1): skip the ask-first confirmation when a digit key rates a
    /// whole selection. A DEVELOPER lever for the owner's own testing -- OFF by default, because
    /// the ask is what stops one keypress from rewriting a hundred ratings. Persist-only (the
    /// bulk-rate path reads the Slint property directly), exactly like `pool18`.
    pub(crate) direct_bulk_rating: bool,
    pub(crate) pool18: bool, // Size fixed preview workers from logical cores minus two (floor four) on the next launch.
    /// v0.8.171 (OWNER RULING) — **HEIC speed priority.** A hardware-lane HEIC decode the browse has
    /// already moved past STOPS between tiles instead of running to completion, freeing the video
    /// engine for the photograph on screen. DEFAULT OFF: it is a real trade (a shot you browse back
    /// to re-decodes), and the owner ruled it "better fit for a toggleable option … rather than
    /// universal default". Live — read per decode, so a flip applies to the next photograph.
    pub(crate) heic_speed_priority: bool,
    /// v1.0.0-rc TAIL (OWNER RULING) — **CMYK JPEG decoding: Falcon, or Windows' colour-managed
    /// codec.** A 4-component (CMYK / YCCK) JPEG carries no colour profile in the overwhelming
    /// majority of cases, so every decoder has to ASSUME one. Falcon assumes none and does the
    /// straight ink arithmetic; Windows assumes a default print profile, which is also what
    /// Photoshop does (U.S. Web Coated (SWOP) v2 under the default settings) — and Photoshop is the
    /// owner's colour ground truth. Measured on the committed fixtures: Falcon lands within 5 of the
    /// source picture, Windows 96 away; on an untagged press file the second is the one that looks
    /// like every other app on the machine. DEFAULT OFF (Falcon's own conversion) because it is
    /// portable, deterministic and keeps DCT shrink-on-load. Live — read per decode, so a flip
    /// applies to the next photograph. Windows-only row (`platform::PLATFORM.cmyk_route_visible`);
    /// the value persists on macOS but nothing there can turn it on.
    pub(crate) cmyk_os_route: bool,
    /// v1.0.0-rc (queue item 31, sheet 2.5d) — **HOVER TO PREVIEW.** Rest the pointer on a Review
    /// tile and the photograph appears larger beside the panel. DEFAULT ON (the owner's ruling),
    /// and therefore NO field attribute: the CONTAINER `#[serde(default)]` above sends an absent
    /// key to `impl Default for Settings`, which is the only shape that can express a default-ON
    /// bool (`same_key_clear`'s own note says so; `skip_serializing_if = "bool_is_false"` cannot).
    /// Persist-only — no callback — because the step reads it through the Slint-composed gate
    /// `hover-preview-live`. Pinned by `hover_to_preview_defaults_on_for_an_old_settings_json`.
    pub(crate) hover_to_preview: bool,
    /// v1.0.0-rc (queue item 31, sheet 2.5a answered 09-06) — **APPEARS: AT ONCE.** The owner asked
    /// to test both timings, so the rest is a two-cell row rather than a fixed number. FALSE = the
    /// default third of a second ([`HOVER_REST_MS`]); TRUE = the instant the pointer lands. Same
    /// container-default shape as the row above it. Pinned by
    /// `hover_preview_instant_defaults_off_for_an_old_settings_json`.
    pub(crate) hover_preview_instant: bool,
    /// v0.8.195 (OWNER RULING 2026-08-30, option c) — **EFFICIENCY MODE.** `0` = Auto (follow the
    /// power source), `1` = On (manual quiet mode), `2` = Off. An absent key read as Auto.
    ///
    /// RETIRED by round 2a (26 October 2026): read once by [`migrate_modes`] and never written again
    /// (`skip_serializing`), so the first save after the migration drops the key.
    #[serde(default, skip_serializing)]
    pub(crate) efficiency_mode: u8,
    /// 2026-10-26 (round 2a, owner rulings) — **THE MODE CONTROL.** `0` Performance, `1` Balanced
    /// (the default), `2` Power saver; out of range reads as Balanced ([`mode_from_settings`]). LIVE:
    /// the tick re-reads [`saved_mode`] every pass. Only the user writes it — Power saver on battery
    /// never does (L44).
    pub(crate) mode: u8,
    /// "Use Power saver on battery power" (default on).
    pub(crate) battery_power_saver: bool,
    /// How long Falcon waits in the background before releasing graphics memory, in seconds, for
    /// every mode: 5–300, default 20 (clamped at load).
    pub(crate) bg_wait_s: u32,
    /// The last feature version (major.minor, e.g. "1.1") that showed the welcome guide. Empty on
    /// files from before round 2a, which reads as "1.0" ([`guide_boot`]). Saved the moment the
    /// guide is shown, like `onboarding_shown`.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) guide_seen_feature: String,
    /// The SCHEMA MARKER for the four fields above — the `panels_default_v1` pattern. FIELD-level
    /// serde default (false), deliberately NOT the container default, so a file from before round 2a
    /// (no key) migrates once from `efficiency_mode` ([`migrate_modes`]). Every save stamps true.
    #[serde(default)]
    pub(crate) modes_migrated_v1: bool,
    /// 2026-10-27 (round 2b) — **CUSTOM'S NUMBERS** ([`CustomLimits`]), read by the tick only while
    /// Custom is the mode in effect. New keys, so a file from before round 2b reads Balanced's copy
    /// (the container default) and needs no migration; every value is brought into range at load
    /// ([`CustomLimits::clamped`]). `custom_fps`: −1 follows Balanced's limit (until the user picks),
    /// 0 is Unlimited, otherwise a typed limit in photos a second.
    pub(crate) custom_fps: i32,
    pub(crate) custom_previews_ahead: u32,
    pub(crate) custom_previews_behind: u32,
    pub(crate) custom_sharp_ahead: u32,
    pub(crate) custom_sharp_behind: u32,
    pub(crate) custom_zoomed_ahead: u32,
    pub(crate) custom_zoomed_behind: u32,
    /// 0 Visible only, 1 Visible and nearby, 2 Whole folder ([`ThumbScope::from_index`]).
    pub(crate) custom_thumbs: u8,
    /// The whole folder's cap in MB, 100–2,000 (500 on a file without the key).
    pub(crate) custom_thumbs_mb: u32,
    /// In the background, keep: 0 (only the photos in use), 10, 25 or 50 percent of the card.
    pub(crate) custom_bg_keep: u8,
    /// …released over 0 (at once), 10 or 30 seconds.
    pub(crate) custom_bg_release_s: u32,
    /// v0.8.169 (item 7, OWNER RULING): the hardware-HEIC lane's speculative concurrency cap, set
    /// from Settings → Developer. 0 = UNCAPPED; n > 0 = cap at n (clamped to `LANE_CAP_UI_MAX` on
    /// load). Unlike `pool18` this is LIVE — the tick re-reads `heic_lane_cap()` every pass — and it
    /// is OVERRIDDEN for the whole boot by the `FALCON_HEIC_LANE_CAP` env lever when that is set
    /// (see [`heic_lane_cap`]).
    ///
    /// v0.8.171 (OWNER RULING: *"based on your analysis, default to cap 4 instead of unlimited in
    /// future releases"*) — **AND IT IS AN `Option` NOW, WHICH IS THE ENTIRE MIGRATION.** The ruling
    /// has two halves and the second one is what forced the type: the DEFAULT becomes 4, and an
    /// install that has explicitly chosen something — INCLUDING an explicit Uncapped — keeps it. As
    /// an `i32` those two halves were not expressible: a missing key and a stored `0` both
    /// deserialised to `0`, so honouring one meant overriding the other. `None` is now "this install
    /// has never touched the control" and takes [`HEIC_LANE_CAP_DEFAULT`]; `Some(0)` is the owner
    /// saying Uncapped and is obeyed. [`heic_lane_cap_from_settings`] is that sentence as code.
    ///
    /// The migration is therefore ONE-SHOT and self-erasing: `build_settings` writes `Some(..)`
    /// unconditionally, so the first periodic save after this build turns the absent key into an
    /// explicit one and the default never applies to that install again.
    pub(crate) heic_lane_cap: Option<i32>,
    /// v0.8.172 (G10) — **the witness for an explicit `heic_lane_cap: 0`.** Written `true` by the
    /// Settings → Developer control and by nothing else; absent (false) on every install that has
    /// never used it. Without it a stored `0` is ambiguous between "the owner chose Uncapped" and
    /// "v0.8.169 saved a Slint property default on its ~1 s periodic save", and v0.8.169 wrote that
    /// `0` to every install that ran it. See [`heic_lane_cap_from_settings`] for the full reading and
    /// for exactly whose installs change.
    ///
    /// L43 — WHAT UN-SETS IT: **nothing, and that is the point.** It is a one-way, persistent latch,
    /// which is exactly the class L43 exists to make somebody argue for rather than ship by accident.
    /// The argument: it does not record a STATE, it records an EVENT — "a human has moved this
    /// control at least once" — and that event cannot un-happen. Un-setting it on, say, a move back
    /// to 4 would re-arm the migration against an install whose owner had deliberately chosen
    /// Uncapped a moment earlier, which is the whole failure it was added to prevent. It gates
    /// exactly one thing (how a stored `0` is read) and it is inert for every other value, so a
    /// latched `true` on an install that stores `4` changes nothing at all. Recovery, if it were ever
    /// wanted, is deleting the key from `settings.json` by hand — the same recovery every other
    /// persisted preference has.
    #[serde(default)]
    pub(crate) heic_lane_cap_set: bool,
    #[serde(alias = "motion_toasts")] // v0.8.19: renamed — an old settings.json's motion_toasts key (incl. a persisted OFF) loads into motion_ui; the next save writes the new name
    pub(crate) motion_ui: bool, // v0.8.19 (M4–M7, was motion_toasts): ONE gate for all interface motion — toast slide+fade (M4) + panel-open slide (M5) + immersive chrome crossfade (M6) + HUD chip fades (M7). Default on. Pure UI gate, live-flip, persisted straight off its Slint property like dev_hud. OFF = every transition instant (v0.8.18 behavior)
    pub(crate) auto_orient: bool, // v0.8.0 rotation: honor the EXIF Orientation tag (default on). OFF treats every base as 0 — manual deltas (stage 1b) still apply. No Settings UI row yet (1b adds it).
    pub(crate) use_nvjpeg: bool,
    // v0.9.10 (Mac fix 2): one-shot accel-toggle migration flag. Absent on all pre-v0.9.10 files → the
    // container `#[serde(default)]` fills it false, which triggers the ONE macOS force-ON migration
    // (resolve_accel_migration) that repairs the stale structural `use_nvjpeg=false` those builds wrote;
    // the migration then stamps it true so it never fires again. Inert on Windows (never migrates, value
    // never consulted) — the file just gains this one key, byte-identical behaviour.
    pub(crate) accel_migrated: bool,
    pub(crate) dev_hud: bool,
    pub(crate) diagnostic_logging: bool, // opt-in diagnostic files; never gates durable review data
    pub(crate) faster_raw_preview: bool,
    pub(crate) faster_progressive_thumbnails: bool,
    /// Settings, DEVELOPER, "Title bar" (22 November 2026, for the owner to compare): 0 "Today", 1 "Glass pills" (way A),
    /// 2 "Dark pills" (way B); the title bar's right part in the new glass (toolbar.slint, `tb-way`). The default is 1, "Glass pills" (the owner,
    /// 27 November 2026: "glass pills should now be the default"): a fresh install and an older file without the key read 1;
    /// a saved value is kept.
    pub(crate) title_bar_way: i32,
    /// Settings, DEVELOPER, "Menus' glass" (26 November 2026, a trial for the owner: "I want to try the big panel's glass
    /// for the menus for better readability (it is not just contrast, also the complexity of content behind the text)"):
    /// 0 "Today" (the menus' glass), 1 "Big panels' glass" (Settings' glass), 2 "5 px, 5 : 1" (the menus' frosted glass:
    /// the big panels' way with a 5 px frost and white text at 5 : 1; the owner's pick of 26 November 2026, "frost 5 px at
    /// 5 : 1", also on the font list and the jump lists), THE DEFAULT ("it should be default on": a file without it, and
    /// a value out of range, read 2); `glass_backdrop::MenuGlass`.
    pub(crate) menu_glass_way: i32,
    /// Settings, DEVELOPER, "Filmstrip: blue frame on a step" and "Grid: blue frame on a step" (1 December 2026, a trial
    /// for the owner to compare in a test build: "keep both the fade and instant under a dev mode switch, fade on by
    /// default and let me decide when the test build comes out"): the current photo's blue frame in each list, 0 "Fade"
    /// (the default: a file without the key and a value out of range read 0) or 1 "At once" (`FilmThumb.frame-at-once`,
    /// `GridThumb.frame-at-once`). An older build does not know the two keys: it ignores them and its next save leaves
    /// them out.
    pub(crate) strip_frame_way: i32,
    pub(crate) grid_frame_way: i32,
    /// The Library’s target tile width in logical pixels. A preset stores its nominal width and
    /// Ctrl + wheel stores a target within the selected column count's range, including beyond Large.
    /// An absent or out-of-range width uses Medium.
    pub(crate) roll_tile_w: f32,
    /// An absent marker lets the two old preset widths migrate once, without changing a newly saved custom width.
    #[serde(default)]
    pub(crate) roll_tile_presets_v2: bool,
    /// Last drawable Timeline level. A new Library session always starts in Folder.
    pub(crate) roll_timeline_level: i32,
    /// App-wide Timeline date method and direction, independent of any folder's photo sort.
    pub(crate) roll_timeline_sort: String,
    /// How sibling folders are ordered throughout the Library, independent of each folder's photo sort.
    pub(crate) roll_folder_order: crate::roll_model::FolderOrder,
    /// Settings, LIBRARY, "Leave out helper folders and system files". Off by default. While it is off,
    /// the first completed walk that finds any shows a notice pointing to the option.
    pub(crate) roll_hide_helpers: bool,
    /// Settings, DEVELOPER, "Library scroll bar at the window's edge" (27 November 2026): the Library's scroll bar on the
    /// window's right edge. Off by default; an older settings file has no key and reads as off.
    pub(crate) roll_bar_on_edge: bool,
    /// True once the Library adds the helper notice to the notification log.
    pub(crate) roll_helper_notice_shown: bool,
    /// Group the photos of each direct subfolder and its descendants together.
    pub(crate) roll_merge_by_time: bool,
    /// Library date-cache counts: create above MAKE; retain a subtree's own file above KEEP.
    /// Backend values only until the Library settings controls arrive. KEEP is never below MAKE.
    pub(crate) library_cache_make: u32,
    pub(crate) library_cache_keep: u32,
    /// The interface language: "" follows the system, "en" is English, otherwise a language pack's
    /// code (`i18n.rs`). Applies at the next start. Saved only once chosen, so older settings files
    /// stay byte-identical.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) language: String,
    /// Settings → Developer "Widen controls to fit text": widths tuned to English grow to fit their
    /// text, for checking a translation's layout. Saved only while On.
    #[serde(default, skip_serializing_if = "bool_is_false")]
    pub(crate) fit_text_widths: bool,
    /// The saved Faster/Sharper choice for the window-sized browsing request.
    /// False asks for half the target and true asks for the whole target.
    pub(crate) quality_super: bool,
    /// Prefer the camera's stored JPEG while browsing. Keep the Faster/Sharper choice separately
    /// so disabling this mode restores it. Older files omit this field and load with it off.
    #[serde(default, skip_serializing_if = "bool_is_false")]
    pub(crate) ultrafast: bool,
    // RAW/JPG is session state; legacy raw_mode JSON is ignored, never saved.
    pub(crate) info_open: bool,
    // v0.8.154 (A6, owner ruling Q20): the info panel's READING MODE (0 SIMPLE / 1 STANDARD /
    // 2 FULL) persists across launches. The per-folder sidecar (`SelectionFile.info_view`) already
    // remembered it for a folder you come BACK to; this is the value a folder with no record of its
    // own starts from — including the first folder of every session, which is the case Q20 was
    // filed about ("a photographer who works from the full EXIF list re-clicks the chevron on every
    // launch"). Sidecar wins where it exists; this is the floor under it.
    // v1.0.0-rc (queue item 33, OWNER RULING 2.4a, "the Settings value is a FLOOR; folders keep
    // their own memory"): …and as of this round the sentence above is TRUE of the code as well.
    // EXACTLY ONE control writes this field — Settings → Floating panels → "Info panel view"
    // (`info-view-default` → `set-info-view-default` → `photo_details::apply_info_view_seg` → photo_details'
    // `info_view_pref`, the cell `build_settings` reads). The panel's own "…" and chevron move the
    // LIVE view and the per-folder memory; a folder open restores that memory into the live view.
    // Neither reaches this field. Until item 33 `build_settings` read `app.get_info_view()`, so a
    // folder open carrying a remembered SIMPLE rewrote this global default to SIMPLE a second
    // later — the F4-1 finding, and the reason this doc's own last sentence was false as measured.
    #[serde(default = "existing_info_view_standard")]
    pub(crate) info_view: i32,
    // §43 benchmark: fps at the target-MP image's DCT tiers BRACKETING this screen (sub/super,
    // CPU pool — the scrub path) + at native full res (nvJPEG serial, or parallel CPU without
    // CUDA — the zoom path). 0 = not benchmarked.
    pub(crate) bench_use_synthetic: bool, // benchmark source: false = current folder, true = generated target-MP images
    pub(crate) bench_target_mp: i32,    // benchmark target image size (megapixels; 45 ≈ the R5 II) — synthetic mode
    pub(crate) bench_w: i32,            // the benchmarked image long side (px) — so a reload rebuilds the
                                        // SAME tier labels a folder-mode run showed (its real W isn't the target MP)
    pub(crate) bench_sub_fps: i32,      // SUSTAINED fps at the subsample tier = min(decode, upload) — B4
    pub(crate) bench_super_fps: i32,    // SUSTAINED fps at the supersample tier — B4
    pub(crate) bench_fullres_fps: i32,  // SUSTAINED fps at native full res (the zoomed always-sharp rate) — B4
    pub(crate) bench_full_gpu: bool,    // full-res was timed on nvJPEG (false = the CPU fallback)
    // v0.8.82 (tester issue 9): provenance persisted WITH the record — an old settings.json
    // without the keys loads false/0 (a folder-era result, honestly unannotated).
    pub(crate) bench_synthetic: bool,   // the saved result came from a generated (target-MP) run
    pub(crate) bench_synth_mp: i32,     // the target MP that run used (0 = n/a / folder run)
    // v0.9.60 (W2-5c): the rest of the provenance — the source FORMAT and the pool WIDTH the run
    // measured at. Read only by the macOS result row (`bench_provenance_tail`); Windows persists
    // them like the latencies above and shows nothing. Absent keys load ""/0 (serde default) and
    // the line omits those clauses — a pre-v0.9.60 record cannot say what it did not record. NO
    // schema bump: these annotate the numbers, they do not change what the numbers mean.
    pub(crate) bench_src_fmt: String,
    pub(crate) bench_pool_w: i32,
    // v0.9.23 (one-pool): SERIAL per-decode latency (ms) at each scrub tier, measured by the same
    // bench run (1 warmup + median of 6, single-thread). The macOS elastic pool's smoothness floor
    // = ceil(scrub_fps × lat) derives from these at boot. 0.0 (serde default) on every pre-v0.9.23
    // record → the conservative floor with an honest boot log. Windows persists them too (the bench
    // is shared) but nothing on Windows reads them — the fixed pools are untouched.
    pub(crate) bench_sub_lat_ms: f32,
    pub(crate) bench_super_lat_ms: f32,
    // v0.8.174 (F2c): the long side the Full tier's UPLOAD probe was measured at (px). Equal to
    // bench_w on a machine that carries the whole frame; this box's detail-upload ceiling where it
    // does not — and then the restored result carries the same clamp caption a fresh run shows.
    // 0 (serde default / pre-v0.8.174 file) = nothing recorded → no caption, exactly as before.
    pub(crate) bench_full_probe_res: i32,
    // B4 (v0.7.6): schema version of the persisted bench block. Written as BENCH_SCHEMA_VER whenever a
    // result is saved; 0 (serde default) for pre-B4 decode-only-era saves. On load a mismatch DISCARDS
    // the saved fps (benchmarked stays false → "device not yet tested") so the user re-benches once and
    // the persisted numbers become the honest sustained rate rather than the old optimistic decode-only.
    pub(crate) bench_ver: i32,
    // v0.8.175 (OWNER RULING 2026-08-08, after his stuck-wheel report): the hold has an ESCAPE
    // HATCH on the wheel — a notch whose next frame is not cached advances with the single-press
    // path's proxy and sharpens in place, so this mode may PACE a browse but can never EAT a notch.
    // It is the escape, never the norm: a notch whose frame IS ready still advances sharp, and a
    // spin still paces to the sharp rate (`navigation::wheel_step_decision`).
    pub(crate) zoom_always_sharp: bool, // zoomed browse: rate-cap to bench_fullres_fps, hold sharp frames (no proxy blur) — the "When zoomed" control on the browse-speed popup; DEFAULT off = the wheel grammar (v0.8.123/I3, owner-confirmed)
    pub(crate) keybinds: BTreeMap<String, String>,
    pub(crate) last_dir: String,    // last opened folder — reopened on next launch (empty = none)
    pub(crate) roi_hi_res: bool,    // adaptive hi-res: decode only the zoomed-in region of huge images
    pub(crate) res_limit: i32,      // when roi_hi_res is OFF: the whole-image full-res cap (px)
    pub(crate) output_gamut: i32,   // colour-managed display target: 0 sRGB / 1 Display P3 / 2 Adobe RGB / 3 Rec.2020 / 4 Custom / 5 DCI-P3 / 6 P3 gamma 2.2
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(crate) custom_icc_description: String,
    pub(crate) custom_icc_path: String, // the imported / auto-detected monitor ICC for output_gamut == 4 (empty = none loaded)
    // v0.8.107: the PER-DISPLAY colour configuration — stable display key → that display's chosen
    // gamut + optional custom ICC. The two scalars ABOVE stay live as a mirror of the ACTIVE
    // display's entry: that mirror is what a DOWNGRADE reads (an older build loads the scalars and
    // behaves exactly as it does today) AND the migration (a first boot with scalars and no map
    // assigns the scalar config to the window's display at the first post-show resolution). Only
    // NON-DEFAULT entries are ever inserted, so an untouched install keeps an empty map.
    // `#[serde(default)]` on the container covers a pre-v0.8.107 file, and unknown keys inside an
    // entry are tolerated the same way the rest of the schema tolerates them.
    //
    // v0.8.108 (audit A19) — THE HONEST LIMIT OF THAT DOWNGRADE. `Settings` has no
    // `deny_unknown_fields` and no `#[serde(flatten)]` catch-all, and a save is a FULL REWRITE from
    // the running build's field set. So a v0.8.106 build reading a v0.8.107+ file keeps WORKING, but
    // its first periodic save drops both `display_colors` and `display_colors_migrated`: the ACTIVE
    // display survives through the scalar mirror, every OTHER display's configuration is lost, and a
    // later re-upgrade re-migrates the scalars as if it were a fresh adoption. It is a safe
    // downgrade, not a lossless round-trip — the earlier "zero-risk" wording over-claimed.
    pub(crate) display_colors: BTreeMap<String, DisplayColor>,
    // v0.8.108 (audit A1): the ONE-TIME marker that says the legacy scalars have already been
    // adopted into `display_colors`. PERSISTED — this is the codebase's one-time-upgrade idiom
    // (`info_open_v2`, `panels_migrated`), not a transient boot signal. Written true at the first
    // post-show active-display resolve regardless of outcome, so a later launch on a never-seen
    // display can never be handed the last-active display's gamut + ICC. See
    // [`display_migration_due`].
    pub(crate) display_colors_migrated: bool,
    // web-export / watermark (last-used; presets are the named list)
    pub(crate) wm_type: i32,        // 0 None / 1 Image / 2 Text
    pub(crate) wm_image_path: String,
    pub(crate) wm_text: String,        // Text watermark content
    pub(crate) wm_text_color: i32,     // 0 White / 1 Black / 2 Grey
    pub(crate) wm_font: String,        // Text watermark font family ("" = default system UI font)
    pub(crate) wm_opacity_tier: i32, // 0 Faint / 1 Subtle / 2 Medium / 3 Solid
    pub(crate) wm_size_tier: i32,    // 0 Small / 1 Medium / 2 Large / 3 XL
    // Custom slider values (Phase B): > 0 overrides the tier; 0 = tier-driven (old files → 0).
    pub(crate) wm_opacity_pct: i32,
    pub(crate) wm_size_pct: i32,
    pub(crate) out_quality_custom: i32,
    pub(crate) wm_pos_x: f32,       // logo centre X fraction (0..1)
    pub(crate) wm_pos_y: f32,       // logo centre Y fraction (0..1)
    pub(crate) out_long: i32,       // export long edge (px); 100000 = Full (no downscale)
    pub(crate) out_quality_tier: i32, // 0 Web / 1 Social / 2 Print / 3 Max
    // v1.0.0-rc EXPORT FORMAT (F3): the ./export deliverable's container (last-used; presets carry
    // their own). The struct-level `#[serde(default)]` covers the absent key, and `WebFormat`'s own
    // `Default` is `Jpeg` — so every settings.json written before this build loads as the exact
    // behaviour it was written under, which is the only migration this field needs.
    pub(crate) out_format: falcon_decode::WebFormat,
    // v0.8.187 (W1 i, owner design D24): the export sheet's "append the preset name to filenames"
    // toggle. A field-level `#[serde(default)]` because every settings.json written before this
    // build has no such key, and the absent state must load as OFF (the shipped naming), never as
    // a deserialization failure that would drop the whole file.
    #[serde(default)]
    pub(crate) web_name_suffix: bool,
    pub(crate) watermark_presets: Vec<WmPreset>,
    // Configurable Ctrl+C copy priority (§33). A field-level default (not the struct default) so an OLD
    // settings.json with no `copy_prefs` key loads the full 3-item ranking, not an empty Vec.
    #[serde(default = "default_copy_prefs")]
    pub(crate) copy_prefs: Vec<CopyPref>,
    // (panel_opaque retired in W2/v0.3.57 — the glass MODE is gone, opaque is permanent; an old
    // settings.json's leftover key is silently ignored on load and dropped on the next save.)
    // v0.3.61: the resume-at-last-shot memory lives HERE (Falcon's own settings), NOT in each
    // folder's selection JSON — so a folder stays clean (no falcon_review_data.json) until the user
    // actually flags/rates/rejects a photo. An LRU list of (folder, last-viewed shot name), most-
    // recent last, capped (lru_upsert). Old settings.json without the key load to an empty list.
    #[serde(default)]
    pub(crate) last_viewed: Vec<(String, String)>,
    // v0.8.11 (F3 / task #16): cap the per-folder resume memory so settings.json stays bounded.
    // resume_cap_tier: 0 = Off(0) / 1 = 3 / 2 = 10 (RESUME_CAP_TIERS); resume_cap_custom > 0 = a
    // typed 1..500 value that OVERRIDES the tier (mirrors out_quality_tier/out_quality_custom + eff_).
    // Both are absent on pre-v0.8.11 files → the container `#[serde(default)]` fills them from the
    // Default impl (tier 2 = 10, custom 0), and load_settings then trims a pre-cap bloated last_viewed
    // (grown to the old hard 128) down to that default cap — the migration.
    pub(crate) resume_cap_tier: i32,
    pub(crate) resume_cap_custom: i32,
    // v0.8.27: filmstrip drag-UP → A/B compare — the ± tolerance (degrees) around straight up that
    // classifies a strip drag as a compare drag instead of a horizontal scrub (film_drag_classify).
    // Default 20; clamped 5..45 at load + set (a degenerate cone would be untriggerable / swallow
    // the scrub). Absent on pre-v0.8.27 files → the container `#[serde(default)]` fills it (20).
    pub(crate) film_drag_cone_deg: i32,
    // v0.8.33 (M8): immersive reveal linger — seconds the cull chip / RAW peek stay before they
    // auto-fade once the pointer leaves the corner (and no new cull action fires). Default 3;
    // clamped 1..10 at load + set. Absent on pre-v0.8.33 files → the container `#[serde(default)]`
    // fills it (3). Shared by BOTH reveal surfaces; the DEVELOPER slider tunes it live.
    pub(crate) reveal_linger_sec: i32,
    // v0.8.39: GPU backend memoization. After a successful ORGANIC (all-backends) boot the winning backend
    // token ("vulkan"/"dx12"/"gl"/"metal"/"webgpu") lands here so EVERY later boot constrains the wgpu
    // instance to that ONE proven-fast backend instead of initialising every driver stack (the Arc 140V
    // 5.7 s→0.33 s boot). Empty = not yet memoized → an organic boot. WGPU_BACKEND=<name> overrides for a
    // diagnostic run WITHOUT touching this; WGPU_BACKEND=auto clears it and re-detects. `gpu_adapter` is the
    // informational adapter name (field log only). Both absent on pre-v0.8.39 files → the container
    // `#[serde(default)]` fills them empty → an organic first boot (which then writes them).
    pub(crate) gpu_backend: String,
    pub(crate) gpu_adapter: String,
    // v0.8.43: GPU backend AUTO-TUNE + a DEVELOPER override. `gpu_backend_override` is a NORMAL user
    // setting (serde default None) — a persistent in-app pin DISTINCT from the boot-stamped memo above:
    // Some("vulkan"/"dx12") forces that backend on the next boot; None = Auto (the memo / auto-tune
    // decide). Boot precedence is env > this override > memo > organic. `gpu_backend_timings` is the last
    // auto-tune's compact per-backend init table ("vulkan=172ms dx12=2580ms") — BOOT-SCOPED like the memo
    // (stamped via the v0.8.41 choke point off the live GpuMemo, NOT off a UI property), shown read-only in
    // the DEVELOPER card. Both absent on pre-v0.8.43 files → the container `#[serde(default)]` fills them
    // (None / ""). The override is set through the REGULAR save path (build_settings reads the UI Seg); the
    // timings ride the choke point — so a memo-less rebuild can never drop the timings while one is live.
    #[serde(default)]
    pub(crate) gpu_backend_override: Option<String>,
    pub(crate) gpu_backend_timings: String,
    // v0.8.49: universal sort (the position-chip menu). `sort_last_used` is the GLOBAL last sort the
    // user explicitly picked (encoded "method.asc|desc" — decode_sort_spec). v0.8.61 (owner rule):
    // it NO LONGER participates in resolution — an unconfigured folder always opens Name-ascending
    // (resolve_sort_spec: json attr → MRU → Name). RETAINED AS LEGACY WRITE-ONLY: picks still record
    // it and it still persists, so an older build sharing this settings.json keeps its v0.8.49
    // behaviour and a future revert costs nothing; retiring it would have meant Settings back-compat
    // surgery for zero behavioural gain. `sort_folders` mirrors `last_viewed`: a capped LRU of
    // (folder → encoded spec); folders whose falcon_review_data.json exists store the spec THERE
    // instead and consume no slot (owner rule 3). `sort_cap_*` mirror `resume_cap_*` exactly (same
    // 0/3/10 tiers, same CustomSeg). All absent on pre-v0.8.49 files → `#[serde(default)]`.
    pub(crate) sort_last_used: String,
    pub(crate) sort_folders: Vec<(String, String)>,
    pub(crate) sort_cap_tier: i32,
    // Queue entry 6 (owner, 2 November 2026: "always allow and remove the setting"): the
    // `photo_open_edits` key ("While the folder is loading") is gone. A file that still has it loads
    // as before (no `deny_unknown_fields`) and the next save drops it.
    pub(crate) sort_cap_custom: i32,
    // v0.8.89: the per-folder FLOATING-PANEL min-state MRU (owner feature) — mirrors `sort_folders`: a
    // capped LRU of (folder → encoded "IR" 2-char states, encode_panel_min). Folders whose
    // falcon_review_data.json exists store the state THERE and consume no slot (mirrors owner rule 3); this
    // MRU carries every other folder's memory, trimmed to the SORT cap (eff_resume_cap(sort_cap_*)) at
    // load so settings.json stays bounded. Absent on pre-v0.8.89 files → `#[serde(default)]` = empty.
    #[serde(default)]
    pub(crate) panel_folders: Vec<(String, String)>,
    // v0.8.50 (G2): the folder-grid dock + filmstrip visibility. `grid_open` — the dock's state
    // (default FALSE: first-ever launch = grid closed, owner rule). `grid_dock_w` — the splitter
    // preferred width (default 392 = exactly 3 filmstrip columns). The existing JSON key is
    // retained; only deliberate splitter changes replace it, never temporary window fitting.
    // `film_visible` — the filmstrip's shown state (default true; edge-pill-only access). All
    // absent on pre-v0.8.50 files → the container `#[serde(default)]` fills them from Default.
    pub(crate) grid_open: bool,
    pub(crate) grid_dock_w: f32,
    pub(crate) film_visible: bool,
    // v0.8.65 (C3/H5): opt-in window-geometry memory. `remember_geometry` defaults OFF; BOTH fields
    // skip serialization when off/absent, so an OFF install writes NO geometry keys — settings.json
    // stays byte-identical to pre-v0.8.65 (absent-from-settings == today's behaviour, no migration).
    // `win_geom` = the last NORMAL-state window rect (PHYSICAL px) + the maximized flag, latched from
    // winit Moved/Resized events (never while minimized / maximized[rect] / OS-fullscreen / immersive)
    // and persisted through the EXISTING ~1 s periodic save — its JSON dedup IS the debounce, so a
    // window drag never storms the writer. Restore happens at boot before the window shows, behind a
    // monitor sanity clamp (`saved_rect_usable`).
    #[serde(default, skip_serializing_if = "bool_is_false")]
    pub(crate) remember_geometry: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) win_geom: Option<SavedWinGeom>,
    // v0.8.67 (D): the welcome/onboarding panel's shown-once latch. Absent (old files / fresh
    // installs) = the panel shows on the next primary launch. v0.8.76: latched true AT BOOT-SHOW
    // (`onboarding_boot` + an immediate save nudge — latching only on close let an exit with the
    // panel still open flush false, and the welcome returned every launch). Skip-when-false so a
    // pre-v0.8.67 settings.json stays byte-identical until the panel has actually been shown (the
    // remember_geometry pattern). The Settings footer's "Show welcome" re-opens it on demand
    // without touching the latch semantics.
    #[serde(default, skip_serializing_if = "bool_is_false")]
    pub(crate) onboarding_shown: bool,
    // v0.8.69 (E/H2, the OUTPUT contract): sync star ratings out as `xmp:Rating` sidecars so Lightroom /
    // Bridge and others can read them. Default OFF; skip-when-false so a pre-v0.8.69 settings.json stays
    // BYTE-IDENTICAL until the user turns it on (the remember_geometry / onboarding_shown pattern). Live
    // toggle in the Selection panel; turning it on offers a one-time backfill of the folder's existing
    // ratings. Sidecar-only this round (never writes into the image file itself, even a JPEG).
    #[serde(default, skip_serializing_if = "bool_is_false")]
    pub(crate) xmp_sync_ratings: bool,
    // v0.8.92 (L25, the info-panel three-state model): the SCHEMA MARKER. FIELD-level serde
    // default (false) — deliberately NOT the container default — so a pre-v0.8.92 file (no key)
    // reads as OLD-schema and `migrate_info_panel` runs ONCE at load: under the old model the i
    // key toggled `info_open` itself, so a persisted `info_open: false` meant "the user pressed
    // i", NOT a deliberate fully-off — it converts to open + MINIMIZED (the visible "i" stub;
    // closed ≠ gone). A container-level default would defeat the detection (Settings::default()
    // is new-schema `true`, which would also fill the absent key). Every save from this build
    // stamps `true` (build_settings), after which an `info_open: false` is the deliberate
    // Settings fully-off and is respected verbatim.
    #[serde(default)]
    pub(crate) info_open_v2: bool,
    // v0.8.92: TRANSIENT (never serialized/deserialized) — set by `migrate_info_panel` when THIS
    // load converted old-hidden → minimized. main.rs seeds the live `info-min` from it (the
    // per-folder panel memory still overrides at folder-open — restore precedence unchanged) and
    // nudges an immediate save so the marker lands even across a hard kill (the
    // onboarding_latch_now pattern).
    #[serde(skip)]
    pub(crate) info_min_boot: bool,
    // v0.9.16 (Round B assoc, Mac): the first-launch association popup's shown-once latch.
    // v0.9.20: latches TRUE at BOOT the moment the popup is armed-or-opened (`assoc_boot` +
    // an immediate save nudge — the onboarding_boot persist-at-show pattern; latching only on
    // close let an exit before the popup ever appeared on screen flush false, and it resurrected
    // on a later launch). Skip-when-false keeps pre-v0.9.16 files byte-identical; Windows never
    // arms/opens the popup so never writes the key.
    #[serde(default, skip_serializing_if = "bool_is_false")]
    pub(crate) assoc_prompt_shown: bool,
    /// Windows file-icon labels only; never changes RAW viewing or default apps.
    #[serde(default)]
    pub(crate) distinct_raw_icons: bool,
    // v0.9.16 (Round B assoc, Mac): the per-family captured INCUMBENT default handler(s) — the "Reset
    // to previous default" target(s), captured the FIRST time "Make default" runs (owner rule: capture
    // once per key, never overwrite, never capture Falcon's own bundle id). v0.9.17 (FIX 2): the value
    // is now an ENCODED PER-UTI map "uti=bundleid|uti=bundleid" (was a single bundle id) so a
    // multi-vendor RAW user's per-extension defaults are each preserved + restored; a pre-v0.9.17 bare
    // id migrates onto the representative UTI at decode time (see decode_prev_map). One key per family
    // (owner-named assoc_prev_default_<family>), index-aligned with ASSOC_FAMILIES via
    // assoc_prev_defaults() below. Option + skip-when-absent so an untouched install (and every Windows
    // install) writes NO keys.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) assoc_prev_default_jpeg: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) assoc_prev_default_png: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) assoc_prev_default_tiff: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) assoc_prev_default_heic: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) assoc_prev_default_webp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) assoc_prev_default_gif: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) assoc_prev_default_bmp: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) assoc_prev_default_jxl: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) assoc_prev_default_raw: Option<String>,
    // v0.8.97 (the FLOATING-PANELS LAUNCH-PREFERENCE model, owner ruling 2026-07-26): the Settings
    // DISPLAY seg stops mirroring the info panel's live state and becomes a PREFERENCE — how BOTH
    // floating panels (develop, bottom-left; info + EXIF, bottom-right) START when a folder or photo
    // is opened. 0 Hidden / 1 Minimised / 2 On (`PanelsSegCell::index`). Per-folder memory still wins
    // where it exists (owner Q1) and each panel's own controls stay independent afterwards; clicking a
    // cell ALSO applies it to both panels immediately (owner Q2). Clamped 0..2 at load so a
    // hand-edited value can never index the seg out of range.
    // v0.8.98-close: the FRESH-INSTALL value is the named `default_panels_on()` — wired here AND in
    // the container `Default` impl, so neither door into a config-less first boot can drift. See
    // that fn for the owner ruling it pins.
    #[serde(default = "default_panels_on")]
    pub(crate) panels_default: i32,
    // v0.8.97: the SCHEMA MARKER for the field above — the `info_open_v2` pattern exactly. FIELD-level
    // serde default (false), deliberately NOT the container default, so a pre-v0.8.97 file (no key)
    // reads as OLD-schema and `migrate_panels_default` derives the preference ONCE from the old
    // world's single visibility flag. Every save from this build stamps true (build_settings).
    #[serde(default)]
    pub(crate) panels_default_v1: bool,
    // v0.8.97: the DEVELOP panel's live open flag — `info_open`'s twin, and that panel's first-ever
    // hidden state (before this it had only `raw_min`). Default true. The pair
    // (info_open=false, raw_open=true) stays REPRESENTABLE on purpose: a user who chose the old
    // v0.8.93 "Off" keeps the develop panel visible, so the upgrade is never lossy.
    pub(crate) raw_open: bool,
    // v0.8.97: TRANSIENT (never serialized/deserialized) — set by `migrate_panels_default` when THIS
    // load derived the preference. main.rs nudges an immediate save off it, the `info_min_boot`
    // pattern, and for the same reason: the boot dedup baseline is built from the ALREADY-MIGRATED
    // live properties, so the ~1 s periodic save sees no change and the marker would sit in memory
    // only until some unrelated setting moved. Re-deriving on the next launch is outcome-idempotent
    // (the same `info_open` yields the same cell), but it would silently overwrite a preference the
    // user had changed and not yet saved — so the marker goes to disk on the launch that earned it.
    #[serde(skip)]
    pub(crate) panels_migrated_boot: bool,
    // 2026-10-26 (round 2a): TRANSIENT, the `panels_migrated_boot` twin for `migrate_modes`, for the
    // same reason: the migrated mode and its marker go to disk on the launch that earned them.
    #[serde(skip)]
    pub(crate) modes_migrated_boot: bool,
}

impl Settings {
    pub(crate) fn date_cache_limits(&self) -> date_cache_placement::Limits {
        date_cache_placement::Limits::new(self.library_cache_make, self.library_cache_keep)
    }

    pub(crate) fn set_date_cache_limits(&mut self, limits: date_cache_placement::Limits) {
        self.library_cache_make = limits.make();
        self.library_cache_keep = limits.keep();
    }

    /// Round 2b: Custom's numbers as stored, in range.
    #[must_use]
    pub(crate) fn custom_limits(&self) -> CustomLimits {
        let n = |v: u32| v as usize;
        CustomLimits {
            fps: self.custom_fps,
            previews: (n(self.custom_previews_ahead), n(self.custom_previews_behind)),
            sharp: (n(self.custom_sharp_ahead), n(self.custom_sharp_behind)),
            zoomed: (n(self.custom_zoomed_ahead), n(self.custom_zoomed_behind)),
            thumbs: ThumbScope::from_index(i32::from(self.custom_thumbs)),
            thumbs_mb: self.custom_thumbs_mb,
            bg_keep: self.custom_bg_keep,
            bg_release_s: self.custom_bg_release_s,
        }
        .clamped()
    }

    /// …and back into the fields (the load-time clamp and [`build_settings`]).
    pub(crate) fn set_custom_limits(&mut self, c: CustomLimits) {
        let n = |v: usize| v as u32;
        self.custom_fps = c.fps;
        (self.custom_previews_ahead, self.custom_previews_behind) = (n(c.previews.0), n(c.previews.1));
        (self.custom_sharp_ahead, self.custom_sharp_behind) = (n(c.sharp.0), n(c.sharp.1));
        (self.custom_zoomed_ahead, self.custom_zoomed_behind) = (n(c.zoomed.0), n(c.zoomed.1));
        self.custom_thumbs = c.thumbs.index() as u8;
        self.custom_thumbs_mb = c.thumbs_mb;
        self.custom_bg_keep = c.bg_keep;
        self.custom_bg_release_s = c.bg_release_s;
    }

    /// v0.9.16: the nine `assoc_prev_default_*` fields as an index-aligned array (ASSOC_FAMILIES
    /// order) — the LOAD side of the field↔index mapping (boot seeds the live slot from this; the
    /// save side writes the fields directly in `build_settings`).
    pub(crate) fn assoc_prev_defaults(&self) -> [Option<String>; 9] {
        [
            self.assoc_prev_default_jpeg.clone(),
            self.assoc_prev_default_png.clone(),
            self.assoc_prev_default_tiff.clone(),
            self.assoc_prev_default_heic.clone(),
            self.assoc_prev_default_webp.clone(),
            self.assoc_prev_default_gif.clone(),
            self.assoc_prev_default_bmp.clone(),
            self.assoc_prev_default_jxl.clone(),
            self.assoc_prev_default_raw.clone(),
        ]
    }
}

/// v0.8.65 (C3/H5): serde helper — skip writing `remember_geometry` while it is false so the
/// default-OFF state leaves settings.json untouched (the owner gate: OFF boots write no geometry keys).
fn bool_is_false(b: &bool) -> bool {
    !*b
}

/// v0.8.98-close — OWNER RULING, 2026-07-26, verbatim: **"for new user default, it should always be
/// both panels on"**.
///
/// Both floating panels start On. The info view starts separately in Simple.
/// This value is used in two places:
///   • the container `Default` impl — no settings.json at all (the real first run) and the
///     corrupt-file reset, both of which take `Settings::default()` in `load_settings`;
///   • the field's `#[serde(default = "default_panels_on")]` — a settings.json that parses but has
///     no `panels_default` key. (The container `#[serde(default)]` would already cover that today;
///     the field-level wiring means it still holds if the container attribute is ever narrowed.)
/// Before this the value was a `2` literal in one place and correct only incidentally: any
/// serde/struct reshuffle could have changed what a new user sees without a single test moving.
///
/// FALSIFIER (L28): return any other cell (`PanelsSegCell::Hidden.index()` /
/// `Minimised.index()`) and BOTH `fresh_install_defaults_to_both_panels_on` (photo_details_model_tests.rs, the
/// no-file `load_settings` path) and `fresh_install_first_open_puts_both_panels_on`
/// (tipgeom_info_develop_tests.rs, the first folder open) fail.
pub(crate) fn default_panels_on() -> i32 {
    PanelsSegCell::On.index()
}

/// Owner: "for new users, or ones that have set their info panel to minimized (neither full nor off),
/// the new small size should be the default. if they prefer the standard size they should have kept it already"
/// Simple shows the right corner pill with the new glass (Pills) and the small card with Legacy blur.
fn default_info_view_simple() -> i32 {
    INFO_VIEW_SIMPLE
}

/// Only a start without a usable settings file is a new install. A readable file without
/// `info_view` belongs to an existing user whose launch view was Standard.
fn existing_info_view_standard() -> i32 {
    INFO_VIEW_STANDARD
}

/// Restore the saved grid width with the existing corrupt-value guard.
pub(crate) fn restore_grid_width(app: &MainWindow, saved_width: f32) {
    let preferred = if (264.0..=4096.0).contains(&saved_width) { saved_width } else { 392.0 };
    app.set_grid_preferred_w(preferred);
    app.set_grid_dock_w(preferred); // the first visible grid tick fits the final launch geometry
}

/// v0.8.65 (C3/H5): the persisted window rect — outer position + inner size in PHYSICAL px (the same
/// space the immersive save/restore uses) plus the maximized flag. `max: true` restores maximized with
/// this rect underneath as the un-maximize target (Windows restore semantics). Never records a
/// fullscreen/immersive state — those are gated out at the latch.
///
/// v0.8.128 (W-5, mirroring the branch's B1.1): …and the SCALE the rect was measured at. A physical
/// size is meaningless before a window exists, and this is not a theory — it is what Slint's winit
/// adapter does, in shared code both trunks run (`winitwindowadapter.rs::resize_window`, the
/// `WinitWindowOrNone::None` arm):
///
/// ```text
/// let scale_factor = self.window().scale_factor() as _;   // still 1.0 — no window yet
/// attributes.borrow_mut().inner_size = Some(size.to_logical::<f64>(scale_factor).into());
/// ```
///
/// with Slint's own comment beside it: "we've computed the desired size based on a factor of 1 and
/// provided the physical size will be wrong when the window is created". So a `PhysicalSize(w, h)`
/// handed to the pre-show restore is stored as LOGICAL `(w, h)`, and winit then multiplies it by the
/// real scale at creation: on a 4 K @ 150 % display — the owner's own — a remembered window comes
/// back 1.5x too large, every launch, compounding nothing but wrong from the first one.
///
/// The record now carries its own divisor, so the restore converts with the number the rect was
/// written by and asks no screen anything. `0.0` = a legacy record written before this version
/// (serde default) → the pre-v0.8.128 path, byte-identical.
///
/// POSITION IS DELIBERATELY NOT CONVERTED ON THIS TRUNK. The same adapter's `set_position` stores a
/// `PhysicalPosition` verbatim into the window attributes with no scale arithmetic at all, so the
/// origin half was never wrong here. (The mac trunk DOES convert it, because winit divides a
/// physical position by mainScreen's scale on that platform — a different bug with a different
/// cause, and copying its fix here would introduce the defect it fixes there.)
///
/// NOT `Eq` since this version — an `f32` field. Nothing compares these for hashing; `PartialEq` is
/// what the tests and the settings-dedup use.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct SavedWinGeom {
    pub(crate) x: i32,
    pub(crate) y: i32,
    pub(crate) w: u32,
    pub(crate) h: u32,
    #[serde(default)]
    pub(crate) max: bool,
    /// The window's `scale_factor()` when this rect was latched. `0.0` = not recorded (legacy).
    #[serde(default)]
    pub(crate) scale: f32,
}

/// v0.8.11 (F3 / task #16): the resume-position cap presets — how many folders keep a last-viewed
/// mark for the "resume?" prompt. Index 0 = 0 (OFF: no prompt, forget all) / 1 = 3 / 2 = 10 (default).
pub(crate) const RESUME_CAP_TIERS: [i32; 3] = [0, 3, 10];
/// Effective resume cap: a typed custom value (> 0) OVERRIDES the named tier (mirrors `eff_pct`).
pub(crate) fn eff_resume_cap(custom: i32, tier: i32) -> i32 {
    eff_pct(custom, &RESUME_CAP_TIERS, tier)
}
/// Trim the resume LRU to its `cap` most-recent entries, evicting from the FRONT (oldest). `cap == 0`
/// clears the list entirely (the "remember nothing" state). Pure; unit-tested.
pub(crate) fn trim_resume_lru(list: &mut Vec<(String, String)>, cap: usize) {
    if list.len() > cap {
        let excess = list.len() - cap;
        list.drain(0..excess); // evict the oldest (front)
    }
}
/// LRU upsert into the (folder, shot) resume list — move/insert `dir`→`shot` to the most-recent end,
/// then trim to `cap` so `settings.json` stays bounded (F3/#16, v0.8.11: was a hard const 128).
/// `cap == 0` = "remember nothing": the entry is NOT recorded and the whole list is cleared.
/// O(n) over a ≤cap list (tiny).
pub(crate) fn lru_upsert(list: &mut Vec<(String, String)>, dir: &str, shot: &str, cap: usize) {
    list.retain(|(d, _)| d != dir);
    if cap > 0 {
        list.push((dir.to_string(), shot.to_string()));
    }
    trim_resume_lru(list, cap);
}
/// The last-viewed shot recorded for `dir` (the resume ask's source), if any.
pub(crate) fn lru_get(list: &[(String, String)], dir: &str) -> Option<String> {
    list.iter().find(|(d, _)| d == dir).map(|(_, s)| s.clone())
}

/// v0.9.9 (P6): whether the hardware-accelerated finished-image decode slot is AVAILABLE on this
/// platform. "Accel" is ONE concept with two backends: nvJPEG (CUDA, Windows) and Image I/O (the Apple
/// media engine, macOS). The detail/ROI decoders route through the accel slot when this is true AND the
/// runtime toggle (`use_nvjpeg` atomic) is on; turning the toggle off routes every decode to CpuDecoder
/// — the tester's escape hatch. On Windows accel == nvJPEG present; on macOS Image I/O is ALWAYS present
/// (built into the OS — no probe, no CUDA), so accel is available regardless of nvJPEG. Pure so it
/// unit-tests on either host; the sole caller passes `cfg!(target_os = "macos")`. Windows behaviour is
/// bit-identical to the pre-v0.9.9 `nvjpeg_avail` gate (`x || false == x`).
pub(crate) fn accel_avail_for(nvjpeg_avail: bool, is_macos: bool) -> bool {
    nvjpeg_avail || is_macos
}

/// v0.9.10 (Mac fix 2): the ONE-SHOT accel-toggle migration decision. Pre-v0.9.9 macOS builds persisted
/// `use_nvjpeg = false` while that value was STRUCTURALLY false (the ImageIODecoder slot was unreachable,
/// so the toggle was never a user choice); v0.9.9's restore then honored that stale false and silently
/// kept the Image I/O slot off (the tester saw `engine=cpu` until they flipped the toggle by hand). This
/// migration fires EXACTLY ONCE on macOS: when the settings predate the `accel_migrated` flag, force the
/// accel toggle ON (ignoring the stale persisted value) and STAMP the flag so it persists via the normal
/// save path. After that the user's own on/off choice round-trips normally (turning it off sticks). Windows
/// NEVER migrates (`is_macos = false`): it returns the persisted toggle unchanged and leaves the flag
/// untouched — bit-identical to the v0.9.9 restore. Pure so it unit-tests on either host. Returns
/// `(effective_accel_on, accel_migrated_after)`.
pub(crate) fn resolve_accel_migration(
    persisted_use_nvjpeg: bool,
    accel_migrated: bool,
    is_macos: bool,
) -> (bool, bool) {
    if is_macos && !accel_migrated {
        (true, true) // one-shot: force ON now, stamp migrated so the NEXT boot honors the user's choice
    } else {
        (persisted_use_nvjpeg, accel_migrated)
    }
}

/// 1.0.15 (RC1 audit #1): the accelerator's boot state as `(choice, runtime, accel_migrated)`.
/// `choice` is what the user chose (after the one-shot Mac migration) and is what every save
/// writes; `runtime` is whether accelerated decoding runs THIS launch — the choice AND
/// availability. They used to be one value: a launch without nvJPEG (first launch before the CUDA
/// runtime, Remote Desktop, a driver update) started with the runtime flag Off, saved it as the
/// choice, and the next launch with the runtime present restored that Off. A deliberate Off stays
/// Off. Pure, so it unit-tests on either host.
pub(crate) fn accel_boot_state(
    persisted_use_nvjpeg: bool,
    accel_migrated: bool,
    is_macos: bool,
    available: bool,
) -> (bool, bool, bool) {
    let (choice, migrated) = resolve_accel_migration(persisted_use_nvjpeg, accel_migrated, is_macos);
    (choice, choice && available, migrated)
}

/// v0.8.98 (v0.8.97-audit C9): THE "did the folder actually change?" memory behind a landed scan —
/// the gate on `photo_details::apply_panels_open` (and on apply_scan's live-attrs merge).
///
/// That test used to read `cur_dir`, which is deliberately something else: "the last folder that
/// actually had PHOTOS" (next-launch memory + the picker's start directory). Two ordinary sequences
/// leave it stale while a scan really has landed elsewhere, and a stale value makes the NEXT genuine
/// open compute "same folder" and SKIP resolving the panels:
///   • a PHOTO-LESS open (A → empty B → back to A): `cur_dir` never left A, so returning to A looked
///     like a rescan and neither A's remembered layout nor the launch preference was applied;
///   • a plain no-argv LAUNCH, where `cur_dir` is seeded with the REMEMBERED last folder — so the
///     first folder the user opens (the picker starts in exactly that folder) looked like a rescan
///     and the launch preference never applied at all, on the commonest launch there is.
/// So the scan domain gets its OWN memory: every landed scan records its folder, photos or not.
///
/// A same-folder RESCAN (a delete/recover/move post-op, a re-sort, re-opening the folder already
/// open) still answers false and still skips the restore — that is the whole reason the test exists,
/// and the live UI already holds the user's arrangement there.
///
/// The two halves are separate calls on purpose (`opens_new_folder` reads, `record` writes at the
/// scan tail): the fix is one part "test the right thing" and one part "record unconditionally", and
/// a regression in either half must be able to fail on its own.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub(crate) struct LastScannedDir(String);

impl LastScannedDir {
    /// Boot seed. `init_dir` is the argv / file-association folder ("" on a plain launch);
    /// `had_photos` is main's `len0 > 0` — the SAME condition that gates the boot panel resolution,
    /// so this holds exactly "the folder whose panels have already been resolved". A boot that
    /// resolved nothing (plain launch, or an argv folder that turned out to hold no photos) leaves
    /// it EMPTY and the first real open is a genuine open. Deliberately NOT `boot.last_dir`: that is
    /// next-launch memory, not a scan that landed in this session.
    pub(crate) fn at_boot(init_dir: &str, had_photos: bool) -> LastScannedDir {
        LastScannedDir(if had_photos { init_dir.to_string() } else { String::new() })
    }

    /// Does the scan that just landed on `dir` open a DIFFERENT folder from the last one scanned?
    pub(crate) fn opens_new_folder(&self, dir: &str) -> bool {
        self.0 != dir
    }

    /// v0.8.99 (R0c): the N7 folder-tag guard's question — is `dir` the folder the viewer is
    /// actually LOOKING AT right now?
    ///
    /// The post-op rescan queues (`reload_req`, `sort_reload_req`) tag their request with the folder
    /// the operation ran on, and the tick drains it only if the user is still there — a folder
    /// switch mid-op must not yank them back. That guard used to ask `cur_dir`, and `cur_dir` is
    /// "the last folder that had PHOTOS": after A → a PHOTO-LESS B, `cur_dir` still says A while B
    /// is on screen, so a rescan queued for A fired and yanked the user out of B. Same staleness as
    /// the C9 panel gate and the M2 sort merge, one queue over.
    ///
    /// A never-scanned memory (`""` — a plain launch) is on screen for NOTHING: the empty string is
    /// not a folder, and no queue can post a request for it (every poster returns early on an empty
    /// `cur_dir`). Spelled out rather than left to string equality so the degenerate case cannot
    /// quietly become "yes".
    pub(crate) fn still_on_screen(&self, dir: &str) -> bool {
        !self.0.is_empty() && !self.opens_new_folder(dir)
    }

    /// The folder this memory names, for a caller that must TAG something with it rather than
    /// compare against it (v0.8.131, F-P4: the [Restore] stash carries the folder its photographs
    /// came from). Empty = nothing has been scanned in this session.
    pub(crate) fn dir(&self) -> &str {
        &self.0
    }

    /// The scan tail: remember this folder UNCONDITIONALLY. `_had_photos` is taken and DELIBERATELY
    /// IGNORED — it is the condition guarding the sibling `cur_dir` update two lines above the call
    /// site, and honouring it here is precisely the C9 bug. Taking it makes the difference explicit
    /// where the two writes sit side by side, and it is what lets the unit test falsify the rule:
    /// an implementation that respected it fails on the photo-less-detour repro.
    pub(crate) fn record(&mut self, dir: &str, _had_photos: bool) {
        self.0 = dir.to_string();
    }
}

/// v0.8.98-close: a same-folder rescan's live-vs-disk SORT decision — the sort-domain SIBLING of the C9
/// panel gate above, and the same defect, one domain over.
///
/// A same-folder rescan (a delete / recover / move post-op, a sort pick's order (`order_again`),
/// re-opening the folder already open) must trust the LIVE `sort` attr over the disk copy just read: the pre-swap
/// flush rides the async writer, so the file can lag a sort pick by a beat. A DIFFERENT folder has
/// no live state that belongs to it — its disk attr stands, alone.
///
/// The whole correctness of that rests on "same folder as what?", and the rescan used to ask
/// `cur_dir` — which is the last folder that had PHOTOS, not the last folder a scan landed on. After
/// A → a photo-less B → back to A, `cur_dir` never left A, so the return trip answered "same
/// folder" and merged the LIVE attrs — which by then are **B's** — into A's sort resolution. Same
/// instrument as the panel gate now: `LastScannedDir`, read before the scan tail records this one.
///
/// Pure over its arguments so the decision itself is unit-testable, not just the memory behind it.
pub(crate) fn sort_attr_at_rescan(
    same_folder: bool,
    live: Option<&str>,
    disk: Option<&str>,
) -> Option<String> {
    if same_folder { live.or(disk) } else { disk }.map(str::to_string)
}

/// v0.8.97: the ONE-SHOT settings migration to the launch-preference model — the `info_open_v2`
/// pattern, one schema marker later. Old-schema files (no `panels_default_v1` key → the FIELD-level
/// serde false) derive the preference ONCE from the old world's single visibility flag and are then
/// new-schema forever. Runs AFTER `migrate_info_panel`, deliberately: that migration converts a
/// pre-v0.8.92 `info_open: false` (which meant "the user pressed i", not "hidden") into
/// open+minimized first, so the `false` this sees is only ever the DELIBERATE v0.8.93 Settings Off —
/// exactly the users who should land on Hidden. The just-converted case is read off the transient
/// `info_min_boot` and lands on Minimised, so the two migrations agree about what the user asked for
/// instead of one immediately expanding what the other just parked.
///
/// Returns the derived cell (for the caller's one log line), or `None` when nothing was migrated.
/// Idempotent: the marker is stamped in the same pass and every save re-stamps it (build_settings),
/// so a re-run can never re-derive over a preference the user has since changed.
pub(crate) fn migrate_panels_default(s: &mut Settings) -> Option<PanelsSegCell> {
    if s.panels_default_v1 {
        return None; // new-schema — the persisted preference is the user's own
    }
    s.panels_default_v1 = true;
    let cell = if !s.info_open {
        PanelsSegCell::Hidden
    } else if s.info_min_boot {
        PanelsSegCell::Minimised
    } else {
        PanelsSegCell::On
    };
    s.panels_default = cell.index();
    s.panels_migrated_boot = true; // the caller nudges an immediate save (see the field's doc)
    Some(cell)
}

/// The background wait's range and default, in seconds (owner rulings, 25–26 October 2026).
pub(crate) const BG_WAIT_MIN_S: u32 = 5;
pub(crate) const BG_WAIT_MAX_S: u32 = 300;
pub(crate) const BG_WAIT_DEFAULT_S: u32 = 20;

/// 2026-10-26 (round 2a): the ONE-SHOT migration from Efficiency mode to the mode control — the
/// `panels_default_v1` pattern. A file from before round 2a (no `modes_migrated_v1` key) maps its
/// stored Efficiency choice once, as ruled: Auto (and a missing key, which read as Auto) → Balanced
/// with Power saver on battery; On → Power saver; Off → Balanced with the battery switch off. The
/// marker is stamped in the same pass and by every save, so a re-run can never re-derive over a mode
/// the user has since chosen.
///
/// Returns the mode it set (for the caller's one log line), or `None` when nothing was migrated.
///
/// FALSIFIER (L28): drop the marker's early return and the second-load row of
/// `efficiency_settings_migrate_once` reddens; swap the On and Off arms and its mapping rows redden.
pub(crate) fn migrate_modes(s: &mut Settings) -> Option<u8> {
    if s.modes_migrated_v1 {
        return None;
    }
    s.modes_migrated_v1 = true;
    let (mode, battery) = match efficiency_mode_from_settings(i32::from(s.efficiency_mode)) {
        EFFICIENCY_ON => (MODE_POWER_SAVER, true),
        EFFICIENCY_OFF => (MODE_BALANCED, false),
        _ => (MODE_BALANCED, true),
    };
    s.mode = mode;
    s.battery_power_saver = battery;
    s.modes_migrated_boot = true; // the caller nudges an immediate save
    Some(mode)
}

/// A version's FEATURE number — major and minor, with the patch dropped — so "1.0.15" and "1.0.16"
/// are the same feature release and "1.1.0" is a new one. An empty or unreadable value is 1.0: the
/// last feature release before the guide recorded which one showed it.
#[must_use]
pub(crate) fn feature_version(v: &str) -> (u32, u32) {
    let mut parts = v.trim().split('.').map(|p| p.trim().parse::<u32>().ok());
    match (parts.next().flatten(), parts.next().flatten()) {
        (Some(major), Some(minor)) => (major, minor),
        _ => (1, 0),
    }
}

/// The running build's feature version as the guide records it ("1.1").
#[must_use]
pub(crate) fn feature_version_text(v: &str) -> String {
    let (major, minor) = feature_version(v);
    format!("{major}.{minor}")
}

/// 2026-10-26 (round 2a): **DOES THE WELCOME GUIDE OPEN AT BOOT, AND IN WHICH WORDING?** Returns
/// `(open, updating)`. A first run opens it with the first-run wording (`onboarding_boot`'s rule);
/// an install whose guide last showed for an older FEATURE version opens it once with the wording for
/// people who already use Falcon. A patch update (1.0.15 → 1.0.16) does not.
///
/// FALSIFIER (L28): compare whole version strings instead of [`feature_version`] and the patch row
/// of `the_guide_returns_once_per_feature_update` reddens with a guide at every patch.
#[must_use]
pub(crate) fn guide_boot(onboarding_shown: bool, seen_feature: &str, running: &str) -> (bool, bool) {
    if !onboarding_shown {
        return (true, false);
    }
    let updated = feature_version(seen_feature) < feature_version(running);
    (updated, updated)
}

/// 1.1.0-rc.1 (issue #11): orders two version strings by SemVer 2.0 precedence, so
/// "1.1.0-rc.1" < "1.1.0-rc.2" < "1.1.0" < "1.1.1": major.minor.patch numerically, then a pre-release
/// below its release, its dot-separated parts compared in turn (numbers numerically and below words;
/// the shorter run lower). Build metadata (`+…`) is ignored. `None` when either is unreadable.
#[must_use]
#[cfg(any(windows, test))]
pub(crate) fn version_cmp(a: &str, b: &str) -> Option<std::cmp::Ordering> {
    use std::cmp::Ordering::{Equal, Greater, Less};
    fn parse(v: &str) -> Option<([u64; 3], Vec<&str>)> {
        let v = v.trim();
        let v = v.split_once('+').map_or(v, |(core, _)| core);
        // The pre-release comes off first: "1.1.0-rc.1".split('.') would read "0-rc" as the patch.
        let (core, pre) = v.split_once('-').map_or((v, None), |(core, pre)| (core, Some(pre)));
        let mut nums = core.split('.').map(|p| p.parse::<u64>().ok());
        let numbers = [nums.next()??, nums.next()??, nums.next()??];
        if nums.next().is_some() { return None; }
        let pre: Vec<&str> = pre.map_or_else(Vec::new, |p| p.split('.').collect());
        if pre.iter().any(|id| id.is_empty()) { return None; }
        Some((numbers, pre))
    }
    let ((na, pa), (nb, pb)) = (parse(a)?, parse(b)?);
    Some(na.cmp(&nb).then_with(|| match (pa.is_empty(), pb.is_empty()) {
        (true, true) => Equal,
        (true, false) => Greater,
        (false, true) => Less,
        (false, false) => {
            for (x, y) in pa.iter().zip(&pb) {
                let order = match (x.parse::<u64>(), y.parse::<u64>()) {
                    (Ok(x), Ok(y)) => x.cmp(&y),
                    (Ok(_), Err(_)) => Less,
                    (Err(_), Ok(_)) => Greater,
                    (Err(_), Err(_)) => x.cmp(y),
                };
                if order != Equal { return order; }
            }
            pa.len().cmp(&pb.len())
        }
    }))
}

/// 1.1.0-rc.1 (issue #11): the folder beside settings.json that records every version that has run,
/// one empty file named by its version. WRITE-ONCE: a launch only adds its own name and nothing
/// rewrites or deletes one, so nothing can lower the newest — not a save from an older window still
/// open, not a stale queued write, not another process, not a build from before this record.
/// (Review R1, 28 October: it was a settings.json field first, which every save rewrites from the
/// saving window's boot-time copy, so an older window's next save put its lower value back.)
#[cfg(any(windows, test))] // Windows-only consumer; pinned by tests on every host
pub(crate) const VERSIONS_RUN_DIR: &str = "versions-run";

/// 1.1.0-rc.1 (issue #11): is `running` older than a version that has already run? Then it never
/// offers the update prompt (going back stays Settings' Update, owner, 27 October). By version
/// precedence ([`version_cmp`]); an unreadable name is never newer.
#[must_use]
#[cfg(any(windows, test))] // Windows-only consumer; pinned by tests on every host
pub(crate) fn older_than_a_version_run<'a>(ran: impl IntoIterator<Item = &'a str>, running: &str) -> bool {
    ran.into_iter().any(|v| version_cmp(running, v) == Some(std::cmp::Ordering::Less))
}

/// 1.1.0-rc.1 (issue #11): boot's read and record of [`VERSIONS_RUN_DIR`] (`dir`). Answers whether this
/// build is older than one already run ([`older_than_a_version_run`]), and records `running` either way
/// — this build's Cargo version, valid SemVer, so always a plain file name — at once, so a hard kill
/// can't lose it; an existing record is never truncated or rewritten. A missing or unreadable folder
/// reads as nothing run; a failed record is logged and retried at the next launch.
#[must_use]
#[cfg(any(windows, test))] // Windows-only consumer; pinned by tests on every host
pub(crate) fn newest_version_boot(dir: &Path, running: &str) -> bool {
    let ran: Vec<String> = std::fs::read_dir(dir)
        .map(|rd| rd.flatten().filter_map(|e| e.file_name().into_string().ok()).collect())
        .unwrap_or_default();
    if !ran.iter().any(|v| v == running) {
        let made = std::fs::create_dir_all(dir)
            .and_then(|()| std::fs::OpenOptions::new().write(true).create(true).truncate(false).open(dir.join(running)));
        if let Err(e) = made {
            log_event(&format!("assoc: couldn't record version {running} as run ({e})"));
        }
    }
    older_than_a_version_run(ran.iter().map(String::as_str), running)
}

/// What the update prompt shows at this launch ([`update_prompt`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg(any(windows, test))] // Windows-only consumer; pinned by tests on every host
pub(crate) enum UpdatePrompt {
    /// Not set up for photos, already open here, or an older version than one already used.
    Nothing,
    /// Running from the temp folder (inside the zip): say to extract it first; no Update button.
    ExtractFirst,
    /// "Update to Falcon {version}" with Update and Not now.
    Offer,
}

/// 1.1.0-rc.1 (issue #11): **DOES THE UPDATE PROMPT SHOW?** The owner's diagram (27 October): photos
/// are set to open in Falcon (`registered`), but not in this exe (`opens_here`), and this build is not
/// older than one already used. Running from the temp folder turns the offer into "extract it first".
/// Nothing is remembered: Not now asks again at the next launch, until photos open here.
#[must_use]
#[cfg(any(windows, test))] // Windows-only consumer; pinned by tests on every host
pub(crate) fn update_prompt(registered: bool, opens_here: bool, older_than_newest: bool, from_temp: bool) -> UpdatePrompt {
    if !registered || opens_here || older_than_newest {
        UpdatePrompt::Nothing
    } else if from_temp {
        UpdatePrompt::ExtractFirst
    } else {
        UpdatePrompt::Offer
    }
}

/// 1.1.0-rc.1 (issue #11): is `exe` inside `dir`? Both are resolved first (the temp folder can be a
/// short 8.3 name or a link), then compared component by component. Unresolvable → false. Boot asks it
/// with `std::env::temp_dir()`: Explorer runs an exe opened inside a zip from a temp copy.
#[must_use]
#[cfg(any(windows, test))] // Windows-only consumer; pinned by tests on every host
pub(crate) fn exe_under(dir: Option<&std::path::Path>, exe: &std::path::Path) -> bool {
    let (Some(dir), Ok(exe)) = (dir.and_then(|d| d.canonicalize().ok()), exe.canonicalize()) else { return false };
    exe.starts_with(dir)
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            scrub_fps: 30.0,
            wheel_nav: true, // Default On; serde preserves an explicitly saved false.
            same_key_clear: true, // v0.8.37 (FIX B): same-key rating clear — default ON (a fresh install + old settings.json both get it via the container serde default)
            scrub_wait_cache: false,
            async_blur: true, // B1: pool-side blur is the fix — default ON (dev toggle can revert)
            ram_l2: true, // v0.7.7: RAM keep-alive cache — default ON (dev toggle can revert)
            detail_sched: true, // v0.7.9: browse-priority detail scheduling — default ON (dev toggle can revert)
            frost_thumb: true, // A3: frost-from-thumb — default ON (dev toggle can revert; live flip)
            direct_bulk_rating: false, // v0.8.130 (W2-2): ask first, always, until the owner turns this off himself
        pool18: true, // A3: the decode pool at logical cores − 2, at least 4 (`decode_pool_workers`) — default ON (dev toggle persists; applies on restart)
        heic_speed_priority: false, // v0.8.171 (OWNER RULING): a trade the owner opts into, never a default
        cmyk_os_route: false, // v1.0.0-rc TAIL (OWNER RULING): Falcon's own conversion is the default
        // v1.0.0-rc (queue item 31, sheet 2.5d): ON. The feature is the owner's own, and the
        // container serde default carries this to every settings.json written before it existed.
        hover_to_preview: true,
        // v1.0.0-rc (queue item 31, sheet 2.5a): the third-of-a-second rest is the default cell.
        hover_preview_instant: false,

        // Retired (round 2a); read only by the migration, so its default is the old Auto.
        efficiency_mode: EFFICIENCY_AUTO,
        // 2026-10-26 (round 2a): new installs start on Balanced with Power saver on battery, and
        // are already on the new schema (the `panels_default_v1` rule).
        mode: MODE_BALANCED,
        battery_power_saver: true,
        bg_wait_s: BG_WAIT_DEFAULT_S,
        guide_seen_feature: String::new(),
        modes_migrated_v1: true,
        // 2026-10-27 (round 2b): Custom starts as a copy of Balanced (`CustomLimits::BALANCED_COPY`,
        // the one spelling of it; `custom_starts_as_balanced_and_keeps_its_own_numbers` pins the two).
        custom_fps: CustomLimits::BALANCED_COPY.fps,
        custom_previews_ahead: CustomLimits::BALANCED_COPY.previews.0 as u32,
        custom_previews_behind: CustomLimits::BALANCED_COPY.previews.1 as u32,
        custom_sharp_ahead: CustomLimits::BALANCED_COPY.sharp.0 as u32,
        custom_sharp_behind: CustomLimits::BALANCED_COPY.sharp.1 as u32,
        custom_zoomed_ahead: CustomLimits::BALANCED_COPY.zoomed.0 as u32,
        custom_zoomed_behind: CustomLimits::BALANCED_COPY.zoomed.1 as u32,
        custom_thumbs: 2, // ThumbScope::WholeFolder, Balanced's (a `const` cannot call `index`)
        custom_thumbs_mb: CustomLimits::BALANCED_COPY.thumbs_mb,
        custom_bg_keep: CustomLimits::BALANCED_COPY.bg_keep,
        custom_bg_release_s: CustomLimits::BALANCED_COPY.bg_release_s,
        // v0.8.171 (OWNER RULING): ABSENT, which is the whole point — `None` is not "uncapped",
        // it is "this install has never touched the control", and `heic_lane_cap_from_settings`
        // turns it into HEIC_LANE_CAP_DEFAULT. v0.8.169 wrote `0` here and that is what made the
        // ruling's two halves inexpressible; see the field's own doc.
        heic_lane_cap: None,
        // v0.8.172 (G10): no witness — a fresh install has never touched the control, so a `0` it
        // ever grows can only have come from the control writing one.
        heic_lane_cap_set: false,
            motion_ui: true, // v0.8.19 (M4–M7): interface motion — default ON (the DEVELOPER “Interface motion” row live-flips it for the A/B)
            auto_orient: true, // v0.8.0: EXIF auto-orientation — default ON (matches Photos/LR)
            use_nvjpeg: true,
            accel_migrated: false, // v0.9.10 (Mac fix 2): fresh install → false; the macOS one-shot migration stamps it true (a fresh Mac install migrates a default-ON toggle to ON — a harmless no-op)
            // Hidden by default (Phase C, the Figma experimental main hides it) — existing users'
            // saved value wins; only fresh installs change.
            dev_hud: false,
            diagnostic_logging: false,
            faster_raw_preview: true,
            faster_progressive_thumbnails: true,
            title_bar_way: 1,
            menu_glass_way: 2,
            strip_frame_way: 0,
            grid_frame_way: 0,
            roll_tile_w: CellSize::MEDIUM.width as f32,
            roll_tile_presets_v2: true,
            roll_timeline_level: 0,
            roll_folder_order: Default::default(),
            roll_timeline_sort: encode_sort_spec(SortMethod::Taken, false),
            roll_hide_helpers: false,
            roll_bar_on_edge: false,
            roll_helper_notice_shown: false,
            roll_merge_by_time: true,
            library_cache_make: date_cache_placement::Limits::default().make(),
            library_cache_keep: date_cache_placement::Limits::default().keep(),
            language: String::new(),
            fit_text_widths: false,
            quality_super: true,
            ultrafast: false,
            info_open: true,
            info_view: default_info_view_simple(),
            bench_use_synthetic: false, // default: measure the folder you actually opened
            bench_target_mp: 45, // the R5 II's 45 MP / ~8192 px long side
            bench_w: 0,
            bench_sub_fps: 0,
            bench_super_fps: 0,
            bench_fullres_fps: 0,
            bench_full_gpu: true,
            bench_synthetic: false, // v0.8.82: no result yet → no provenance to declare
            bench_synth_mp: 0,
            bench_src_fmt: String::new(), // v0.9.60 (W2-5c): nothing measured → nothing to name
            bench_pool_w: 0,
            bench_sub_lat_ms: 0.0, // v0.9.23: not measured — the Mac floor stays conservative
            bench_super_lat_ms: 0.0,
            bench_full_probe_res: 0, // v0.8.174: no run yet → no probe size, so no clamp caption
            bench_ver: 0, // never benched → no schema; a real run writes BENCH_SCHEMA_VER (B4)
            zoom_always_sharp: false,
            // v0.8.65 (C3/H4): the BASIC actions seed alongside ACTIONS (same id→default-key shape;
            // token keys like "Left"/"Tab" can never collide with the printable ACTIONS defaults).
            keybinds: ACTIONS
                .iter()
                .chain(BASIC_ACTIONS)
                .map(|(id, _, d)| (id.to_string(), d.to_string()))
                .collect(),
            last_dir: String::new(),
            roi_hi_res: true,
            res_limit: 16384,
            output_gamut: 0, // sRGB — colour-managed conversion only kicks in for a non-sRGB choice
            custom_icc_path: String::new(),
            custom_icc_description: String::new(),
            // v0.8.107: no per-display entries on a fresh install — only NON-default choices are
            // ever inserted, so an untouched profile keeps an empty map (and a hotel projector or a
            // one-off dock never adds one).
            display_colors: BTreeMap::new(),
            // v0.8.108: a fresh install has nothing to migrate, but the marker is only ever written
            // TRUE by the first post-show resolve — so a default record still says "not yet done"
            // and the (no-op) migration decision is taken exactly once, on that install too.
            display_colors_migrated: false,

            wm_type: 0,
            wm_image_path: String::new(),
            wm_text: String::new(),
            wm_text_color: 0,
            wm_font: String::new(),
            wm_opacity_tier: 2,
            wm_size_tier: 1,
            wm_opacity_pct: 0,
            wm_size_pct: 0,
            out_quality_custom: 0,
            wm_pos_x: 0.92,
            wm_pos_y: 0.92,
            out_long: 2048,
            out_quality_tier: 1,
            out_format: falcon_decode::WebFormat::Jpeg, // v1.0.0-rc (F3): the shipped format
            web_name_suffix: false, // v0.8.187 (W1 i): the shipped naming stays the default
            watermark_presets: Vec::new(),
            copy_prefs: default_copy_prefs(),
            last_viewed: Vec::new(),
            resume_cap_tier: 2, // v0.8.11 (F3): default = 10 folders (RESUME_CAP_TIERS[2])
            resume_cap_custom: 0, // 0 = tier-driven
            film_drag_cone_deg: 20, // v0.8.27: ±20° drag-up-to-compare cone (DEVELOPER slider, 5..45)
            reveal_linger_sec: 3, // v0.8.33 (M8): immersive reveal linger (DEVELOPER slider, 1..10 s)
            gpu_backend: String::new(), // v0.8.39: no GPU memo until an organic boot writes one
            gpu_adapter: String::new(),
            gpu_backend_override: None, // v0.8.43: Auto — no user pin until the DEVELOPER card sets one
            gpu_backend_timings: String::new(), // v0.8.43: filled by the first auto-tune (organic) boot
            sort_last_used: "name.asc".to_string(), // v0.8.49: Name ascending = the historic scan order
            sort_folders: Vec::new(),
            sort_cap_tier: 2, // v0.8.49: default = 10 folders (the resume cap's tiers, shared)
            sort_cap_custom: 0, // 0 = tier-driven
            panel_folders: Vec::new(), // v0.8.89: per-folder floating-panel min-state MRU (shares the sort cap)
            grid_open: false, // v0.8.50 (G2): first-ever launch = grid closed (owner rule)
            grid_dock_w: 392.0, // v0.8.50 (G2): exactly 3 filmstrip columns (128·3 + 8)
            film_visible: true, // v0.8.50 (G2): the filmstrip shows until the edge pill hides it
            remember_geometry: false, // v0.8.65 (C3/H5): geometry memory — default OFF (owner spec)
            win_geom: None,
            onboarding_shown: false, // v0.8.67 (D): welcome panel not yet shown → first primary launch shows it
            xmp_sync_ratings: false, // v0.8.69 (E/H2): XMP rating sync — default OFF (skip-when-false → old files byte-identical)
            info_open_v2: true, // v0.8.92 (L25): a FRESH install (or corrupt-file reset) is already new-schema — only real pre-v0.8.92 FILES (absent key → the FIELD-level serde false) migrate
            info_min_boot: false, // v0.8.92: transient migration signal — never persisted
            distinct_raw_icons: false,
            assoc_prompt_shown: false, // v0.9.16 (Round B, Mac): first-launch assoc popup not yet shown
            assoc_prev_default_jpeg: None, // v0.9.16 (Round B, Mac): no incumbent captured yet (all nine)
            assoc_prev_default_png: None,
            assoc_prev_default_tiff: None,
            assoc_prev_default_heic: None,
            assoc_prev_default_webp: None,
            assoc_prev_default_gif: None,
            assoc_prev_default_bmp: None,
            assoc_prev_default_jxl: None,
            assoc_prev_default_raw: None,
            // Both panels start On, independently of the info view's size.
            panels_default: default_panels_on(),
            panels_default_v1: true, // fresh install / corrupt-file reset = already new-schema (the info_open_v2 rule)
            raw_open: true, // the develop panel starts visible (its pre-v0.8.97 behaviour, which had no hidden state)
            panels_migrated_boot: false, // v0.8.97: transient migration signal — never persisted
            modes_migrated_boot: false, // 2026-10-26: the same, for the mode migration
        }
    }
}

/// v0.8.36 (ITEM 2): a corrupt-settings warning stashed at load (before the events centre exists) and
/// drained once by the tick into the events centre. Global so `load_settings` needn't grow a slot param.
/// It holds the preserved copy's file name (`None` inside: it could not be preserved). The sentence
/// is composed when drained, because the load runs before this run's language is chosen; the log
/// line at the load keeps its own English copy.
static SETTINGS_WARN: Mutex<Option<Option<String>>> = Mutex::new(None);
pub(crate) fn take_settings_warn() -> Option<String> {
    let kept = SETTINGS_WARN.lock().unwrap_or_else(|e| e.into_inner()).take()?;
    Some(match kept {
        Some(name) => tr_format!(
            "Settings file was unreadable — kept as {name} and reset to defaults (keybinds/presets)",
            name = name
        ),
        None => i18n::tr("Settings file was unreadable — couldn't preserve it; reset to defaults").to_string(),
    })
}
pub(crate) fn load_settings() -> Settings {
    // v0.8.36 (ITEM 2): distinguish an ABSENT file (first run — silently default) from a PRESENT-but-
    // unparseable one (corrupt — do NOT silently swallow it into Default, which would lose keybinds, the
    // per-folder resume LRU, and saved watermark/export presets). Mirror the selection-JSON N14 pattern:
    // preserve the bad file as settings.json.corrupt[N] and surface a visible events-centre warning.
    let s: Settings = match config_dir().map(|d| d.join("settings.json")) {
        // v0.8.151: the byte cap, ahead of the read — a multi-GB settings.json was a boot-time
        // allocation attempt, and the corrupt-preserve recovery below could not help because it
        // only runs after the read. Over-cap reads as ABSENT (first-run defaults), file untouched.
        Some(p) if config_file_over_cap(&p, "settings") => Settings::default(),
        Some(p) => match std::fs::read_to_string(&p) {
            Ok(txt) => match serde_json::from_str(&txt) {
                Ok(parsed) => parsed,
                Err(e) => {
                    let preserved = preserve_corrupt_file(&p);
                    let kept = preserved
                        .as_ref()
                        .map(|bak| bak.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default());
                    // The log's English; the events centre composes its own from `kept` (take_settings_warn).
                    let msg = match &kept {
                        Some(name) => format!(
                            "Settings file was unreadable — kept as {name} and reset to defaults (keybinds/presets)"
                        ),
                        None => "Settings file was unreadable — couldn't preserve it; reset to defaults".to_string(),
                    };
                    log_event(&format!("settings: PARSE FAILED for {} ({e}) — {msg}", p.display()));
                    *SETTINGS_WARN.lock().unwrap_or_else(|x| x.into_inner()) = Some(kept);
                    Settings::default()
                }
            },
            Err(_) => Settings::default(), // absent/unreadable → defaults silently (normal first run)
        },
        None => Settings::default(),
    };
    let mut s = normalize_loaded_settings(s);
    date_cache_placement::set_limits(s.date_cache_limits());
    crate::mac_experiment::prepare_settings(&mut s, crate::mac_experiment::fixture_only());
    if crate::mac_experiment::ci_smoke() { s.diagnostic_logging = true; } // isolated automated run only
    if crate::mac_experiment::active() { s.assoc_prompt_shown = true; }
    s
}

/// The browsing-speed popup's title for a rate: the top stop reads "Max (up to 120 fps)", every
/// other rate "<n> fps".
pub(crate) fn fps_title(f: f32) -> slint::SharedString {
    if f >= 120.0 {
        i18n::tr("Max (up to 120 fps)").into()
    } else {
        tr_format!("{fps} fps", fps = f.round() as i32).into()
    }
}

/// Apply saved input choices before the first event; do not replace an explicit Off with defaults.
pub(crate) fn apply_input_settings(app: &MainWindow, settings: &Settings) {
    let f = settings.scrub_fps.clamp(1.0, 120.0);
    app.set_scrub_fps(f);
    app.set_fps_text(fps_title(f));
    app.set_wheel_nav(settings.wheel_nav);
    app.set_same_key_clear(settings.same_key_clear); // v0.8.37 (FIX B): mirror the persisted same-key-clear flag into the live toggle (read at keyboard-rate dispatch time)
    app.set_scrub_wait_cache(settings.scrub_wait_cache);
}

pub(crate) fn apply_preview_settings(app: &MainWindow, settings: &Settings) {
    app.set_quality_super(if settings.quality_super { 1 } else { 0 });
    app.set_ultrafast(settings.ultrafast);
}

/// v0.8.98-close: the post-read NORMALIZATION every loaded `Settings` goes through — the resume /
/// sort caps, the range clamps, the spec-token validation, and one-shot schema migrations.
///
/// A pure LIFT out of `load_settings` (which keeps only the read + corrupt-file dispatch above), so
/// that the first-boot path is addressable by a test: a config-less first run IS
/// `normalize_loaded_settings(Settings::default())` — the value the no-file arm produces, put through
/// this identical tail. Testing the tail by re-implementing it (the only alternative, short of
/// mutating `LOCALAPPDATA` under a parallel test runner) is exactly how a first-boot assertion drifts
/// away from what first boot does.
pub(crate) fn normalize_loaded_settings(mut s: Settings) -> Settings {
    // v0.8.11 (F3 / #16): enforce the resume-position cap at load. On the FIRST launch after upgrade
    // the two keys are absent → they default to tier 2 (cap 10), so a pre-cap last_viewed (grown to
    // the old hard 128) is trimmed to 10 here — the migration. Idempotent afterwards; also clamps a
    // hand-edited tier/custom into range so the UI array-index + eff_resume_cap can't go out of bounds.
    s.resume_cap_tier = s.resume_cap_tier.clamp(0, 2);
    s.resume_cap_custom = if s.resume_cap_custom > 0 { s.resume_cap_custom.clamp(1, 500) } else { 0 };
    let cap = eff_resume_cap(s.resume_cap_custom, s.resume_cap_tier) as usize;
    trim_resume_lru(&mut s.last_viewed, cap);
    // v0.8.49: the sort-memory cap — clamp + trim exactly like the resume cap above (same tiers,
    // same migration shape), and validate the persisted spec tokens (hand-edited/unknown → default).
    s.sort_cap_tier = s.sort_cap_tier.clamp(0, 2);
    s.sort_cap_custom = if s.sort_cap_custom > 0 { s.sort_cap_custom.clamp(1, 500) } else { 0 };
    let scap = eff_resume_cap(s.sort_cap_custom, s.sort_cap_tier) as usize;
    trim_resume_lru(&mut s.sort_folders, scap);
    if decode_sort_spec(&s.sort_last_used).is_none() {
        s.sort_last_used = "name.asc".to_string();
    }
    s.sort_folders.retain(|(_, spec)| decode_sort_spec(spec).is_some());
    // v0.8.89: the per-folder panel-min MRU shares the SORT cap — validate (drop hand-edited garbage
    // values) then trim exactly like sort_folders so settings.json stays bounded.
    s.panel_folders.retain(|(_, v)| decode_panel_min(v).is_some());
    trim_resume_lru(&mut s.panel_folders, scap);
    // v0.8.27: filmstrip compare-cone — clamp a hand-edited value into the classifier's sane range.
    s.film_drag_cone_deg = s.film_drag_cone_deg.clamp(5, 45);
    // v0.8.33 (M8): immersive reveal linger — clamp a hand-edited value into the tuner's range.
    s.reveal_linger_sec = s.reveal_linger_sec.clamp(1, 10);
    if !s.roll_tile_presets_v2 {
        s.roll_tile_w = match s.roll_tile_w {
            154.0 => CellSize::MEDIUM.width as f32,
            260.0 => CellSize::LARGE.width as f32,
            width => width,
        };
        s.roll_tile_presets_v2 = true;
    }
    if !(CellSize::SMALL.width as f32..=CellSize::MAX_WIDTH as f32).contains(&s.roll_tile_w) {
        s.roll_tile_w = CellSize::MEDIUM.width as f32;
    }
    s.set_date_cache_limits(s.date_cache_limits());
    // v0.8.169 (item 7): the HEIC lane cap — 0 keeps its "uncapped" meaning and a hand-edited
    // number lands inside the control's own range (see `LANE_CAP_UI_MAX` for its 18; `admission_cap`
    // mins against the costly cap, so a number above that cap cannot mean anything). A
    // NEGATIVE hand edit is not "cap at -3", it is nonsense — and nonsense means unarmed, the same
    // answer `heic_lane_cap_from_env` gives a typo.
    // v0.8.171: the clamp runs INSIDE the Option — an absent key stays absent (it is not a value
    // to sanitise, it is the absence of one), and only a number someone actually stored is bounded.
    s.heic_lane_cap = s.heic_lane_cap.map(|n| n.clamp(0, LANE_CAP_UI_MAX as i32));
    // v0.8.92 (L25): ONE-SHOT migration to the info-panel three-state model — an old-schema
    // `info_open: false` was "the user pressed i" (the old key toggled visibility), not a
    // deliberate fully-off; it becomes open + minimized (the visible stub). main.rs seeds the
    // live info-min off the transient flag and nudges the marker to disk. LOGGED ONCE PER
    // PROCESS: load_settings runs twice at boot (the early pool-sizing read at main.rs `boot` +
    // the main apply) — both in-memory copies migrate identically, the line dedupes.
    if migrate_info_panel(&mut s) {
        static INFO_MIGRATION_LOGGED: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if !INFO_MIGRATION_LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            log_event("settings: info panel migrated to the three-state model (minimized)");
        }
    }
    // v0.8.97: clamp the persisted launch preference into the seg's own range BEFORE anything reads
    // it (a hand-edited 7 would otherwise reach `PanelsSegCell::from_index` as a None the callers
    // have to guess around), then run the one-shot derivation. Ordered AFTER `migrate_info_panel`
    // on purpose — see that function's doc: it is what makes a `false` here mean the deliberate
    // v0.8.93 Off rather than the pre-v0.8.92 pressed-i state. LOGGED ONCE PER PROCESS for the same
    // reason the line above is: load_settings runs twice at boot (the early pool-sizing read at
    // main.rs `boot` + the main apply), both copies migrate identically, and the line dedupes.
    s.panels_default = s.panels_default.clamp(0, 2);
    if let Some(cell) = migrate_panels_default(&mut s) {
        static PANELS_MIGRATION_LOGGED: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if !PANELS_MIGRATION_LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            log_event(&format!(
                "settings: floating-panels launch default migrated to {}",
                cell.label()
            ));
        }
    }
    // 2026-10-26 (round 2a): Efficiency mode becomes the mode control, ONCE (the marker), then the
    // stored mode and wait are clamped into range (a hand-edited 9 is Balanced; a wait outside 5–300 s
    // lands on its nearest end). LOGGED ONCE PER PROCESS for the two-reads-at-boot reason above.
    if let Some(mode) = migrate_modes(&mut s) {
        static MODES_MIGRATION_LOGGED: std::sync::atomic::AtomicBool =
            std::sync::atomic::AtomicBool::new(false);
        if !MODES_MIGRATION_LOGGED.swap(true, std::sync::atomic::Ordering::Relaxed) {
            log_event(&format!(
                "settings: Efficiency mode migrated to the mode control — {}, Eco on battery {}",
                mode_log_name(mode),
                if s.battery_power_saver { "on" } else { "off" }
            ));
        }
    }
    s.mode = mode_from_settings(i32::from(s.mode));
    s.bg_wait_s = s.bg_wait_s.clamp(BG_WAIT_MIN_S, BG_WAIT_MAX_S);
    // Round 2b: Custom's numbers, into their ranges (a hand-edited 900 previews ahead is 200).
    let custom = s.custom_limits();
    s.set_custom_limits(custom);
    s
}
pub(crate) fn save_settings(s: &Settings) {
    save_settings_with(&SETTINGS_SAVES, WRITER.get().map(|h| &h.tx), config_dir().as_deref(), s, &gpu_memo_snapshot());
}
/// [`save_settings`] with its inputs named, for the tests: the attempt record, the writer's queue
/// (`None`: not started), the config folder and the GPU memo. Issue #11 batch B1: every outcome is
/// recorded in `saves`, the early failures included.
pub(crate) fn save_settings_with(
    saves: &'static SettingsSaves,
    tx: Option<&std::sync::mpsc::Sender<WriteMsg>>,
    dir: Option<&Path>,
    s: &Settings,
    memo: &GpuMemo,
) {
    let Some(d) = dir else {
        log_event("settings: no config dir — not saved");
        saves.fail_now();
        return;
    };
    if let Err(e) = std::fs::create_dir_all(d) {
        log_event(&format!("settings: create_dir failed ({e}) — not saved"));
        saves.fail_now();
        return;
    }
    // v0.8.41: the serialization CHOKE POINT. Stamp the live GPU memo onto EVERY settings save (read from
    // the single global source) so no save path — via `build_settings` or not — can persist memo-less JSON
    // while a memo is live. Makes the v0.8.39 "rebuilt Settings dropped the memo" class structurally
    // impossible instead of relying on each caller to thread the field.
    match settings_payload(s, memo) {
        // v0.8.36: durable via the background writer (a disk failure is surfaced async by the writer).
        Ok(bytes) => enqueue_settings(saves, tx, &d.join("settings.json"), bytes),
        Err(e) => {
            log_event(&format!("settings: serialize failed ({e})"));
            saves.fail_now();
        }
    }
}

/// Issue #11 batch B1: settings.json's save attempts, the review writer's ticket pattern for the one
/// file that has no folder (so no visit ever clears it). Holds the newest attempt's ticket and its
/// status; `None` = nothing attempted yet in this process.
pub(crate) struct SettingsSaves(Mutex<(u64, Option<ReviewSaveStatus>)>);
impl SettingsSaves {
    pub(crate) const fn new() -> Self {
        Self(Mutex::new((0, None)))
    }
    /// An attempt that failed before reaching the writer (no config folder, the folder, serialization).
    fn fail_now(&self) {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *s = (s.0 + 1, Some(ReviewSaveStatus::Failed));
    }
    /// The answer for attempt `ticket`: only the newest attempt's answer counts, so an older success
    /// never clears a newer failure.
    pub(super) fn complete(&self, ticket: u64, ok: bool) {
        let mut s = self.0.lock().unwrap_or_else(|e| e.into_inner());
        if s.0 == ticket {
            s.1 = Some(if ok { ReviewSaveStatus::Saved } else { ReviewSaveStatus::Failed });
        }
    }
    pub(crate) fn status(&self) -> Option<ReviewSaveStatus> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).1
    }
}
/// The process's settings.json attempts ([`SettingsSaves`]).
pub(crate) static SETTINGS_SAVES: SettingsSaves = SettingsSaves::new();

/// B1: settings.json onto the writer, its attempt published as pending first and sent under the same
/// lock (the review writer's rule). Both inline fallbacks (the writer never started, or gone) record
/// the real result and log a failure; neither drops it.
fn enqueue_settings(
    saves: &'static SettingsSaves,
    tx: Option<&std::sync::mpsc::Sender<WriteMsg>>,
    target: &Path,
    data: Vec<u8>,
) {
    let msg = {
        let mut s = saves.0.lock().unwrap_or_else(|e| e.into_inner());
        *s = (s.0 + 1, Some(ReviewSaveStatus::Pending));
        let msg = WriteMsg::Settings { target: target.to_path_buf(), data, ticket: s.0, saves };
        match tx {
            Some(tx) => match tx.send(msg) { Ok(()) => return, Err(e) => e.0 },
            None => msg,
        }
    };
    let WriteMsg::Settings { target, data, ticket, saves } = msg else { unreachable!() };
    let result = write_atomic(&target, &data);
    saves.complete(ticket, result.is_ok());
    match result {
        Ok(()) => save_failure_ended(&target),
        Err(e) => log_event(&format!("settings: inline save failed ({e})")),
    }
}

/// B1: does the shutdown's settings save write? If the settings changed since the last load or
/// enqueued save (a snapshot that won't serialize for the comparison counts as changed: the old
/// best-effort save), or the last attempt is pending or failed ([`final_flush_needed`]).
#[must_use]
pub(crate) fn settings_final_save_needed(baseline: &str, s: &Settings, status: Option<ReviewSaveStatus>) -> bool {
    let changed = serde_json::to_string_pretty(s).map_or(true, |j| j != baseline);
    final_flush_needed(changed, matches!(status, Some(ReviewSaveStatus::Pending | ReviewSaveStatus::Failed)))
}
/// v0.8.66 (C3 audit): is this char one of Slint's Private-Use-Area special-key sentinels
/// (U+E000..=U+F8FF)? Slint 1.17 delivers arrows Up/Down, PageUp/PageDown, Insert, the F-keys, etc.
/// (every special key its `key-token` does NOT canonicalize) as PUA chars whose `is_control()` is
/// FALSE — so a naïve "printable" gate would BIND a rebind to one, silently, persisted, and rendered
/// as tofu. Pure; unit-tested (see `is_bindable_char`).
pub(crate) fn is_pua_char(c: char) -> bool {
    ('\u{E000}'..='\u{F8FF}').contains(&c)
}
/// v0.8.66 (C3 audit): is a captured key event's char a bindable printable? It must be a single char
/// that is NOT a control char, NOT a raw space (Space arrives as the "Space" TOKEN, never raw — see
/// `BASIC_TOKENS`), and NOT a Private-Use special-key sentinel (`is_pua_char`). The capture path
/// refuses everything this rejects. Pure; unit-tested.
pub(crate) fn is_bindable_char(c: char) -> bool {
    !c.is_control() && c != ' ' && !is_pua_char(c)
}
/// Render a stored keybind (always empty or a single captured char — see `on_key_typed`) for the
/// Settings list. v0.8.0: a Shift-produced letter arrives as an ASCII UPPERCASE char (e.g. "R"), so
/// it must display as `Shift+R` — otherwise it and its lowercase twin ("r") both showed "R",
/// indistinguishable, and capturing Shift+R onto one action silently unbound the other. A lowercase
/// letter still shows uppercased ("r" → "R"); digits and everything else are left unchanged.
pub(crate) fn pretty_key(k: &str) -> String {
    // v0.8.65 (C3/H4): the BASIC-shortcut tokens ("Left"/"Right"/…) display as keycap glyphs/words.
    // Only the arrows need a glyph; the word tokens (Home/End/Tab/Space/Del) read as keycaps through
    // `key_token_name` below, which is where a language pack names them.
    match k {
        "Left" => return "←".into(),
        "Right" => return "→".into(),
        _ => {}
    }
    let mut it = k.chars();
    match (it.next(), it.next()) {
        (None, _) => "—".into(),
        // v0.9.3 (§66): the Shift prefix comes from the platform table (the future ⌘/⌥/⌃ home).
        // Windows = "Shift+" → byte-identical to the pre-refactor literal (windows_strings_unchanged).
        (Some(c), None) if c.is_ascii_uppercase() => format!("{}{c}", crate::platform::PLATFORM.mod_shift),
        (Some(c), None) if c.is_ascii_lowercase() => c.to_ascii_uppercase().to_string(),
        _ => key_token_name(k).to_string(),
    }
}

/// How a `BASIC_TOKENS` token reads where it is drawn. The token itself stays English in settings
/// and in every Slint comparison; only this display goes through the language pack (the Slint twin
/// is main_window.slint's `key-name`). Anything else passes through unchanged.
pub(crate) fn key_token_name(token: &str) -> &str {
    const NAMES: &[&str] = &[
        tr_noop!("Left"),
        tr_noop!("Right"),
        tr_noop!("Home"),
        tr_noop!("End"),
        tr_noop!("Tab"),
        tr_noop!("Space"),
        tr_noop!("Del"),
    ];
    match NAMES.iter().copied().find(|n| *n == token) {
        Some(name) => i18n::tr(name),
        None => token,
    }
}
/// Build the Settings key rows for one action table. `conflict` (v0.8.65 C3, the J5-3 fix) is the
/// one live capture-collision — (action id, message) — rendered as an inline warning under that row.
fn bind_rows(
    table: &[(&'static str, &'static str, &'static str)],
    map: &HashMap<String, String>,
    capturing: &Option<String>,
    conflict: &Option<(String, String)>,
) -> Vec<KeybindRow> {
    table
        .iter()
        .map(|&(id, label, def)| {
            let key = map.get(id).cloned().unwrap_or_else(|| def.to_string());
            KeybindRow {
                action: id.into(),
                label: i18n::tr(label).into(),
                key: pretty_key(&key).into(),
                capturing: capturing.as_deref() == Some(id),
                warn: match conflict {
                    Some((a, msg)) if a == id => msg.as_str().into(),
                    _ => "".into(),
                },
            }
        })
        .collect()
}
pub(crate) fn keybind_rows(
    map: &HashMap<String, String>,
    capturing: &Option<String>,
    conflict: &Option<(String, String)>,
) -> Vec<KeybindRow> {
    bind_rows(ACTIONS, map, capturing, conflict)
}
/// v0.8.65 (C3/H4): the BASIC SHORTCUTS section's rows (same shape/machinery as `keybind_rows`).
pub(crate) fn basic_rows(
    map: &HashMap<String, String>,
    capturing: &Option<String>,
    conflict: &Option<(String, String)>,
) -> Vec<KeybindRow> {
    bind_rows(BASIC_ACTIONS, map, capturing, conflict)
}
/// v0.8.156 (C3, owner ruling Q8+Q32): the CONTROLS "Reset to defaults" pill's whole body —
/// restore the 17 shipped cull bindings, and report the ONE state that restoring them can create.
///
/// SCOPE (L17 — the verb is a contract, and so is where the control lives): the pill sits in
/// CONTROLS, so it rewrites CONTROLS ids and nothing else. A BASIC binding is never touched, the
/// way [`crate::BASIC_ACTIONS`]' own reset never touches these.
///
/// THE EDGE THAT IS NOT THE BASIC PILL'S. `on_reset_basic_binds`' comment says its token defaults
/// "can never collide with a CONTROLS binding (captures there are printable-only), so this needs no
/// conflict pass". The reverse is NOT true: a BASIC row accepts a printable char as happily as a
/// token, so a user who moves `reject` off "x" and then binds "Delete photo…" to the freed "x" has
/// a legal, conflict-free map — until this pill puts `reject` back on "x". Two actions would then
/// hold one key, and dispatch (main.rs' `iter().find()`) picks between them by HashMap order: a
/// rating keystroke could raise the delete dialog. Nothing may be silently rewritten to prevent it
/// (that is the other section's binding), so the collision is REPORTED instead, through the J5-3
/// inline-warn slot the capture funnel already uses — same channel, same row, and the recovery it
/// names is real (rebinding the BASIC holder frees the key).
///
/// Returns the `(action, message)` pair for that warn slot, `None` when the restored table is
/// duplicate-free — which is every ordinary session, including the shipped map.
///
/// FALSIFIER (L28): drop the `capture_conflict` scan (return `None`) and
/// `reset_cull_binds_restores_the_table_and_reports_a_basic_duplicate`'s warn asserts redden; widen
/// the insert loop to `ACTIONS.iter().chain(BASIC_ACTIONS)` and its `delete` assert reddens; drop
/// one id from the insert loop and its per-id restore assert names which.
pub(crate) fn reset_cull_binds(map: &mut HashMap<String, String>) -> Option<(String, String)> {
    for (id, _, d) in ACTIONS {
        map.insert((*id).to_string(), (*d).to_string());
    }
    // Post-restore, every CONTROLS id holds its own default and the defaults are distinct, so any
    // holder this finds is necessarily an action from the OTHER table.
    ACTIONS.iter().find_map(|(id, _, d)| {
        capture_conflict(map, id, d).map(|holder| {
            (
                (*id).to_string(),
                tr_format!(
                    "{key} is also “{holder}” — rebind that under BASIC SHORTCUTS",
                    key = pretty_key(d),
                    holder = holder
                ),
            )
        })
    })
}

/// v0.8.65 (C3): the display label for any action id, either table (conflict messages).
pub(crate) fn action_label(id: &str) -> String {
    ACTIONS
        .iter()
        .chain(BASIC_ACTIONS)
        .find(|(a, _, _)| *a == id)
        .map(|&(_, label, _)| i18n::tr(label).to_string())
        .unwrap_or_else(|| id.to_string())
}
/// v0.8.65 (C3, the J5-3 fix): would binding `key` to `action` collide with ANOTHER action's current
/// binding (EITHER section)? Returns the holder's display label. This REPLACES the old capture-time
/// "one key → one action" silent clear: a collision now refuses the bind and surfaces an inline
/// warning at the captured row — the other binding is never touched. Pure; unit-tested.
pub(crate) fn capture_conflict(
    map: &HashMap<String, String>,
    action: &str,
    key: &str,
) -> Option<String> {
    let mut holders: Vec<&String> = map
        .iter()
        .filter(|(id, v)| v.as_str() == key && id.as_str() != action)
        .map(|(id, _)| id)
        .collect();
    holders.sort(); // deterministic message when a hand-edited file holds a duplicate
    holders.first().map(|id| action_label(id))
}
/// v0.8.65 (C3/H4): push the LIVE basic-shortcut tokens into the FocusScope's dispatch properties
/// (kb-prev/kb-next/…). Called at boot and after every rebind/reset — the hot path then costs one
/// string compare per arm, no Rust round-trip. An empty value (hand-edited file) leaves that
/// binding dead-but-honest (the row shows "—"); `key-token` never returns "" so nothing false-fires.
pub(crate) fn refresh_basic_keys(a: &MainWindow, map: &HashMap<String, String>) {
    let g = |id: &str| -> slint::SharedString {
        map.get(id).cloned().unwrap_or_default().into()
    };
    a.set_kb_full(g("full"));
    // Stage 5: the mark actions' keys, for the Library's key arm (`library-mark-key`).
    a.set_kb_rate0(g("rate0"));
    a.set_kb_rate1(g("rate1"));
    a.set_kb_rate2(g("rate2"));
    a.set_kb_rate3(g("rate3"));
    a.set_kb_rate4(g("rate4"));
    a.set_kb_rate5(g("rate5"));
    a.set_kb_flag(g("flag"));
    a.set_kb_reject(g("reject"));
    a.set_kb_unflag(g("unflag"));
    a.set_kb_selpanel(g("selpanel")); // the Review panel's key, for the Library's key arm
    a.set_kb_rotcw(g("rotcw")); // R and Shift+R, for the Library's key arm (`library-turn-key`)
    a.set_kb_rotccw(g("rotccw"));
    a.set_kb_compare(g("compare")); // Compare A|B's key, for the Library's key arm
    a.set_kb_prev(g("prev"));
    a.set_kb_next(g("next"));
    a.set_kb_first(g("first"));
    a.set_kb_last(g("last"));
    a.set_kb_cmpswap(g("cmpswap"));
    a.set_kb_cmppin(g("cmppin"));
    a.set_kb_del(g("delete"));
}
/// v0.8.28: compose a context-menu shortcut-peek chip label from the live keymap. Mirrors `pretty_key`
/// so the chip matches the keybind settings list exactly ("r"→"R", "R"→"Shift+R", "z"→"Z"). An
/// unbound/cleared action (absent, or "" after a de-dup collision) yields "" so the MenuItem renders NO
/// chip — distinct from `keybind_rows`, which shows "—" for an unbound settings row. Pure → unit-tested.
pub(crate) fn menu_shortcut(map: &HashMap<String, String>, action: &str) -> String {
    match map.get(action) {
        Some(k) if !k.is_empty() => pretty_key(k),
        _ => String::new(),
    }
}
/// v0.8.28: push the LIVE rebindable shortcut-chip labels into the context-menu MenuItems. Called after
/// the keymap loads AND after every rebind so the peeks always mirror the current bindings.
/// v0.9.3 (§66): the FIXED chips (copy, delete) are now Rust-filled from the platform table too (they
/// were bare Slint defaults) so the ⌘C/⌦ Mac arm is a table swap. Idempotent — re-set to the same
/// value each call; on Windows the values byte-equal the old "Ctrl+C"/"Del" defaults (pinned).
pub(crate) fn refresh_menu_shortcuts(a: &MainWindow, map: &HashMap<String, String>) {
    a.set_sc_rotcw(menu_shortcut(map, "rotcw").into());
    a.set_sc_rotccw(menu_shortcut(map, "rotccw").into());
    a.set_sc_zoom(menu_shortcut(map, "zoom").into());
    a.set_sc_info(menu_shortcut(map, "info").into());
    a.set_sc_full(menu_shortcut(map, "full").into());
    a.set_sc_copy(crate::platform::PLATFORM.copy_shortcut_display.into());
    // v0.8.137 (W3, owner: "multiple keyboard shortcut hints are missing... like deselect"). The
    // v0.8.119 doctrine admits a chip only where the key performs exactly the row's action on the
    // row's target, and "Clear selection" is the cleanest case in either menu: `clear-selection()`
    // takes no index, so there is no thumb-vs-current scope to lie about, and the row's own
    // enablement (`bulk-actions-armed` = count>0 && !compare && !immersive) is a SUBSET of the
    // chord's gate. A fixed chord like Ctrl+C, so it comes from the platform table.
    a.set_sc_deselect(crate::platform::PLATFORM.deselect_shortcut_display.into());
    // v1.0.0-rc (item 27, sheet 2.1 B7): the "Select all" row's cap, from the same table and for the
    // same reason — Ctrl+A is spelled in the FocusScope ladder, not in ACTIONS, so `menu_shortcut`
    // cannot supply it and it is immune to the staleness only keymap-derived caps can suffer. Set
    // through this one chokepoint so every cap in either context menu has exactly one publisher.
    a.set_sc_select_all(crate::platform::PLATFORM.select_all_shortcut_display.into());
    // v0.8.120 (design-sweep O21): from the LIVE keymap, like every sibling chip above. This was
    // the one chip pinned to a platform constant, while `delete` IS rebindable (BASIC_ACTIONS) and
    // the DISPATCH reads the live binding — so rebinding "Delete photo…" to End left the ctx menu
    // teaching "Del", a key that then did nothing at all. `pretty_key` passes "Del" through
    // unchanged, so the Windows default stays byte-identical; on macOS the hardcoded ⌦ literal
    // disappears in favour of the same word the Settings keycap and the Photo menu show — which is
    // also the honest glyph, since a MacBook has no ⌦ key.
    a.set_sc_delete(menu_shortcut(map, "delete").into());
    // v0.8.169 (item 4, OWNER: "Flag and Reject are missing their shortcut previews"). From the LIVE
    // keymap, like every rebindable sibling above — the three mark actions' defaults are p / x / u
    // (main.rs ACTIONS: "flag", "reject", "unflag"), which is exactly what the welcome panel's own
    // key card renders from `keybinds[6..=8]`. An unbound action yields "" and the row shows no chip
    // at all, which is `menu_shortcut`'s documented contract and the only honest answer there.
    a.set_sc_flag(menu_shortcut(map, "flag").into());
    a.set_sc_reject(menu_shortcut(map, "reject").into());
    a.set_sc_unmark(menu_shortcut(map, "unflag").into());
    // v0.8.169 (item 5): the Select row's modifier pair. A FIXED chord like Ctrl+C and Ctrl+D, so it
    // comes from the platform table rather than the keymap — and, like `sc-deselect`, it is immune
    // to the keymap staleness only keymap-derived caps can suffer. Set here anyway (idempotent) so
    // every cap in either context menu has exactly one publisher.
    a.set_sc_select(sel_gesture_chord_display().into());
    // v0.8.184 (D1): the two cull-history caps, from the same table and for the same reason —
    // Ctrl+Z / Ctrl+Y are spelled in the FocusScope ladder, not in ACTIONS, so they are not
    // rebindable and `menu_shortcut` cannot supply them. Set through this one chokepoint anyway
    // (idempotent) so every cap in either context menu has exactly one publisher.
    a.set_sc_undo(crate::platform::PLATFORM.undo_shortcut_display.into());
    a.set_sc_redo(crate::platform::PLATFORM.redo_shortcut_display.into());
    // v0.8.119 (design-sweep Y60, L27): the Selection panel's empty-state hints ride THIS
    // chokepoint. The callers of refresh_menu_shortcuts are exactly the moments a binding can
    // change — the boot seed, every rebind save, and (v0.8.137) the BASIC "Reset to defaults",
    // which rewrites `delete` among others and was missing from this list from v0.8.120, when
    // `sc-delete` moved onto the live keymap. There is no OTHER site, and the hints cannot lag the
    // keycaps beside them.
    let h = selection_empty_hints(map);
    a.set_sel_hint_picks(h.picks.into());
    a.set_sel_hint_rejects(h.rejects.into());
    a.set_sel_hint_rated(h.rated.into());
    a.set_sel_hint_rotated(h.rotated.into());
    a.set_sel_hint_any(h.any.into());
    // v0.8.129 (W1-4): the hidden Selected category's hint rides the same chokepoint. It names no
    // rebindable key at all -- the gesture is a fixed chord -- but it DOES name this platform's
    // modifier, so it belongs to the one function that owns what the panel tells the user to press.
    a.set_sel_hint_selected(sel_hint_selected_text().into());
}

/// v0.8.0: reconcile the loaded keymap after the saved binds overlay the seeded ACTIONS defaults. A
/// pre-v0.8.0 settings file predates the rotate actions and so cannot name them — their seeded
/// defaults ("r"/"R") then collide with a user's saved rebind (e.g. someone who moved Reject onto
/// "r"). With no de-dup, dispatch resolves the doubled key via randomized `HashMap` iteration. For any
/// key held by 2+ actions where at least one holder is a SAVED bind, clear every holder whose binding
/// is a seeded DEFAULT (its action id is absent from `saved`) — the user's saved binding always wins.
/// Returns `(action, key, winner)` per cleared default so the caller can log it. Two SAVED actions
/// sharing a key can't arise from capture (which clears the key from every other action first) and an
/// all-defaults collision is impossible (ACTIONS keys are distinct) — both are left untouched.
pub(crate) fn dedup_keymap(
    km: &mut HashMap<String, String>,
    saved: &BTreeMap<String, String>,
) -> Vec<(String, String, String)> {
    let mut by_key: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (id, key) in km.iter() {
        if !key.is_empty() {
            by_key.entry(key.clone()).or_default().push(id.clone());
        }
    }
    let mut cleared = Vec::new();
    for (key, mut ids) in by_key {
        if ids.len() < 2 {
            continue;
        }
        ids.sort(); // deterministic winner + clear order
        let winner = ids
            .iter()
            .filter(|id| saved.contains_key(*id))
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        if winner.is_empty() {
            continue; // no saved holder → an all-defaults collision (can't happen); leave as-is
        }
        for id in ids.iter().filter(|id| !saved.contains_key(*id)) {
            cleared.push((id.clone(), key.clone(), winner.clone()));
        }
    }
    for (id, _, _) in &cleared {
        if let Some(v) = km.get_mut(id) {
            v.clear();
        }
    }
    cleared
}

/// v1.0.0-rc (queue item 33, sheet 2.4b) — THE DEVELOPER LEVERS, AS THE TWO FOLDS SEE THEM.
///
/// Read off the live Slint properties each tick (`settings_quit::step_dev_fold_counts`) and compared by
/// `dev_fold_counts` against a `Settings` the CALLER supplies — `Settings::default()` at the one
/// call site — so the defaults live in exactly one place (`impl Default for Settings`) and
/// neither this function nor the .slint markup carries a copy of them (ledger L28/L29).
///
/// `gpu_backend_override_set` is a bool and not the string because the card's only question is
/// Auto versus pinned; the call site derives it through `sel_to_override`, the very function
/// `build_settings` persists the field with, so the count asks the question the file answers.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct DevLevers {
    pub(crate) async_blur: bool,
    pub(crate) ram_l2: bool,
    pub(crate) detail_sched: bool,
    pub(crate) frost_thumb: bool,
    pub(crate) pool18: bool,
    pub(crate) direct_bulk_rating: bool,
    pub(crate) film_drag_cone_deg: i32,
    pub(crate) gpu_backend_override_set: bool,
}

/// `(advanced, legacy)` — how many levers in each DEVELOPER fold stand off their default.
///
/// ADVANCED = direct bulk rating · the filmstrip drag-up cone · the GPU backend pin. LEGACY = the
/// five engine bools. That split IS the fold membership the markup mounts, and this is the only
/// place either list is written down in Rust.
///
/// NOT COUNTED, as a rule rather than an omission: Simulate VRAM and the posture benchmark.
/// Neither is persisted — `build_settings` builds no field from either — and a header that says
/// "1 changed" is a claim about what survives a restart, so counting a diagnostic the next launch
/// forgets would make the badge lie the moment the app reopens.
///
/// Pure. FALSIFIER (L28): replace any `defaults.<field>` with the literal that field defaults to
/// and `dev_fold_counts_reads_the_defaults_it_is_given` reddens on that arm.
pub(crate) fn dev_fold_counts(levers: &DevLevers, defaults: &Settings) -> (i32, i32) {
    let advanced = i32::from(levers.direct_bulk_rating != defaults.direct_bulk_rating)
        + i32::from(levers.film_drag_cone_deg != defaults.film_drag_cone_deg)
        + i32::from(levers.gpu_backend_override_set != defaults.gpu_backend_override.is_some());
    let legacy = i32::from(levers.async_blur != defaults.async_blur)
        + i32::from(levers.ram_l2 != defaults.ram_l2)
        + i32::from(levers.detail_sched != defaults.detail_sched)
        + i32::from(levers.frost_thumb != defaults.frost_thumb)
        + i32::from(levers.pool18 != defaults.pool18);
    (advanced, legacy)
}

/// THE FIVE ENTRIES UNDER THE FOLD "CUSTOMIZE NEW GLASS UI" (Settings, DEVELOPER; the owner, 7 December 2026: "fold
/// these new entries under it"), as the fold's count sees them: read off the live Slint properties each tick
/// (`settings_quit::step_dev_fold_counts`), as [`DevLevers`] are. All five are laid out on every platform.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct DevGlassEntries {
    pub(crate) roll_bar_on_edge: bool,
    pub(crate) title_bar_way: i32,
    pub(crate) menu_glass_way: i32,
    pub(crate) strip_frame_way: i32,
    pub(crate) grid_frame_way: i32,
}

/// How many of the fold's five entries stand off their default: the part of the fold's
/// "(N changed)" its card's rows do not give (`glass_trial::rows_changed` gives theirs). A fold's count says that
/// something inside it was changed, so a closed fold shows it. The defaults are the caller's `Settings::default()`,
/// as for [`dev_fold_counts`] (ledger L28/L29).
pub(crate) fn dev_glass_entries_changed(entries: &DevGlassEntries, defaults: &Settings) -> i32 {
    i32::from(entries.roll_bar_on_edge != defaults.roll_bar_on_edge)
        + i32::from(entries.title_bar_way != defaults.title_bar_way)
        + i32::from(entries.menu_glass_way != defaults.menu_glass_way)
        + i32::from(entries.strip_frame_way != defaults.strip_frame_way)
        + i32::from(entries.grid_frame_way != defaults.grid_frame_way)
}

/// Snapshot the current UI/runtime state into a `Settings` for persistence.
pub(crate) fn build_settings(
    app: &MainWindow,
    nv: bool,
    // v0.8.0: the live auto-orient flag. There is NO ui.rs property for it yet (stage 1b owns all
    // UI), so it rides in like `nv` — from the same atomic the workers read.
    auto_orient: bool,
    keymap: &HashMap<String, String>,
    last_dir: &str,
    wm_image_path: &str,
    presets: &[WmPreset],
    last_viewed: &[(String, String)],
    // v0.8.49: the global last-PICKED sort spec (updated only by an explicit menu pick — NOT by
    // opening a folder whose memory differs) + the capped per-folder sort MRU.
    sort_last_used: &str,
    sort_folders: &[(String, String)],
    panel_folders: &[(String, String)], // v0.8.89: the per-folder floating-panel min-state MRU
    // v0.8.107: the per-display colour map. Threaded like `presets`/`last_viewed` rather than read
    // from a process-global (the `gpu_memo_snapshot` shape) ON PURPOSE — the C8 whole-record test
    // excludes every global-sourced field by name, and this one has to stay INSIDE the compare.
    display_colors: &BTreeMap<String, DisplayColor>,
    // v0.8.108 (audit A1): the one-time legacy-migration marker, threaded the same way and for the
    // same reason — it is a PERSISTED decision, so it has to ride inside the compared record.
    display_colors_migrated: bool,
    // v1.0.0-rc (queue item 33, OWNER RULING 2.4a): the info panel's LAUNCH DEFAULT, threaded in
    // from main.rs' `info_view_pref` rather than read off the live property. See the `info_view`
    // field below for why the live read was the bug and not the persistence.
    info_view: i32,
) -> Settings {
    // v0.8.41: the GPU memo is read from the single live source (`gpu_memo_snapshot`, set by the
    // RenderingSetup notifier), NOT a threaded parameter — so a new save path can't rebuild `Settings` and
    // forget it. `save_settings` ALSO stamps it (the choke point); reading it here keeps the periodic dedup
    // honest when ONLY the memo changed (e.g. an adapter-name refresh) so that write isn't skipped.
    let memo = gpu_memo_snapshot();
    let assoc_prev = assoc_prev_snapshot(); // v0.9.16: the captured incumbents' live slot
    let custom = custom_limits_of(app); // round 2b
    let cache_limits = date_cache_placement::limits();
    Settings {
        scrub_fps: app.get_scrub_fps(),
        wheel_nav: app.get_wheel_nav(),
        same_key_clear: app.get_same_key_clear(), // v0.8.37 (FIX B): persist the live toggle off its Slint property (like wheel_nav / motion_ui)
        scrub_wait_cache: app.get_scrub_wait_cache(),
        async_blur: app.get_async_blur(),
        ram_l2: app.get_ram_l2(),
        detail_sched: app.get_detail_sched(),
        frost_thumb: app.get_frost_thumb(),
        direct_bulk_rating: app.get_direct_bulk_rating(), // v0.8.130 (W2-2)
        pool18: app.get_pool18(),
        // v0.8.169 (item 7): straight off the live Slint property, like `pool18` beside it — the
        // tick's ~1 s dirty-compare then writes a click to disk about a second later (ledger L12:
        // persisted at CHANGE, never only at close).
        heic_speed_priority: app.get_heic_speed_priority(),
        // v1.0.0-rc TAIL (OWNER RULING, CMYK): same shape as `heic_speed_priority` above — straight
        // off the live property, persisted at CHANGE by the tick's dirty-compare (ledger L12).
        cmyk_os_route: app.get_cmyk_os_route(),
        // v1.0.0-rc (queue item 31): both hover rows read STRAIGHT OFF the live Slint properties,
        // the `heic_speed_priority` shape above — the control the user clicked is where the choice
        // lives (ledger L44: a blind observer must read the user's own cell), and the tick's ~1 s
        // dirty-compare writes the click about a second later (ledger L12: persisted at CHANGE).
        hover_to_preview: app.get_hover_to_preview(),
        hover_preview_instant: app.get_hover_preview_instant(),
        // Retired (round 2a): never serialized; the value here is only what the struct needs.
        efficiency_mode: EFFICIENCY_AUTO,
        // 2026-10-26 (round 2a): straight off the live Slint properties, like the rows around them —
        // the controls the user clicked are where the choices live (L44: Power saver on battery
        // never writes `mode`, so a battery session saves the user's own choice). The marker is
        // stamped on every save (the `panels_default_v1` rule).
        mode: mode_from_settings(app.get_mode()),
        battery_power_saver: app.get_battery_power_saver(),
        bg_wait_s: (app.get_bg_wait_s().max(0) as u32).clamp(BG_WAIT_MIN_S, BG_WAIT_MAX_S),
        guide_seen_feature: app.get_guide_seen_feature().to_string(),
        modes_migrated_v1: true,
        // Round 2b: Custom's numbers, straight off the card's properties (`custom_limits_of`), the
        // rows' own discipline above — the user's numbers, never what a battery or a release lowered
        // them to (L44).
        custom_fps: custom.fps,
        custom_previews_ahead: custom.previews.0 as u32,
        custom_previews_behind: custom.previews.1 as u32,
        custom_sharp_ahead: custom.sharp.0 as u32,
        custom_sharp_behind: custom.sharp.1 as u32,
        custom_zoomed_ahead: custom.zoomed.0 as u32,
        custom_zoomed_behind: custom.zoomed.1 as u32,
        custom_thumbs: custom.thumbs.index() as u8,
        custom_thumbs_mb: custom.thumbs_mb,
        custom_bg_keep: custom.bg_keep,
        custom_bg_release_s: custom.bg_release_s,
        // v0.8.171: ALWAYS `Some`. Writing the live value unconditionally is what makes the
        // absent-key default a ONE-SHOT migration: after the first save this install has an
        // explicit choice on disk — 4 if it never moved the control, whatever it moved it to
        // otherwise — and the default never speaks for it again.
        heic_lane_cap: Some(app.get_heic_lane_cap()),
        // v0.8.172 (G10): the witness rides the same unconditional save. It is `true` once the
        // control has been used in ANY session (boot mirrors the persisted value straight back into
        // the property), so a deliberate Uncapped survives every later launch.
        heic_lane_cap_set: app.get_heic_lane_cap_set(),
        motion_ui: app.get_motion_ui(),
        auto_orient,
        use_nvjpeg: nv,
        // v0.9.10 (Mac fix 2): the one-shot migration flag rides straight off its Slint property (seeded at
        // boot from resolve_accel_migration). On macOS it is true after the first v0.9.10 boot, so the
        // migration fires exactly once; on Windows it stays at its false default (inert).
        accel_migrated: app.get_accel_migrated(),
        dev_hud: app.get_dev_hud(),
        diagnostic_logging: app.get_diagnostic_logging(),
        faster_raw_preview: app.get_faster_raw_preview(),
        faster_progressive_thumbnails: app.get_faster_progressive_thumbnails(),
        title_bar_way: app.get_title_bar_way(),
        menu_glass_way: app.get_menu_glass_way(),
        strip_frame_way: app.get_strip_frame_way(),
        grid_frame_way: app.get_grid_frame_way(),
        roll_tile_w: app.get_roll_tile_w(),
        roll_tile_presets_v2: true,
        roll_timeline_level: app.get_roll_timeline_level(),
        roll_folder_order: crate::counter_order::folder_order(app),
        roll_timeline_sort: encode_sort_spec(SortMethod::from_i32(app.get_roll_timeline_sort_method()), app.get_roll_timeline_sort_desc()),
        roll_hide_helpers: app.get_roll_hide_helpers(),
        roll_bar_on_edge: app.get_roll_bar_on_edge(),
        roll_helper_notice_shown: app.get_roll_helper_notice_shown(),
        roll_merge_by_time: app.get_roll_merge_by_time(),
        library_cache_make: cache_limits.make(),
        library_cache_keep: cache_limits.keep(),
        language: crate::i18n::app_picker_pref(app.get_language_sel()).to_string(),
        fit_text_widths: slint::ComponentHandle::global::<Theme>(app).get_fit_text(),
        quality_super: app.get_quality_super() != 0,
        ultrafast: app.get_ultrafast(),
        info_open: app.get_info_open(),
        // v1.0.0-rc (queue item 33, OWNER RULING 2.4a, "the Settings value is a FLOOR"): THE
        // PREFERENCE CELL, never the live property.
        //
        // v0.8.154 read `app.get_info_view()` here and called it change-time persistence. It was
        // change-time persistence of the WRONG CHANGE: `photo_details::apply_panels_write` writes the live
        // property at every folder open that carries a remembered layout, so opening a folder you
        // had once read in Simple rewrote the GLOBAL launch default to Simple about a second
        // later — a per-folder arrangement overwriting the floor beneath it, with nothing on
        // screen to say so (ledger L44: the blind observer banks a diff no user made). The floor
        // has ONE writer now, the Settings seg, and this parameter is the cell it writes.
        //
        // STILL CHANGE-TIME (ledger L12), which is what v0.8.154's sentence was right about: the
        // seg's click moves the cell, and the tick's 60-tick dirty compare re-serialises about a
        // second later. Nothing in the shutdown path is load-bearing here.
        //
        // The row: `the_settings_view_is_a_floor_only_the_settings_row_moves` (tipgeom_info_develop_tests.rs)
        // restores SIMPLE through `apply_panels_write` with the pref at FULL and asserts the
        // built record still reads FULL.
        info_view,
        bench_use_synthetic: app.get_bench_use_synthetic(),
        bench_target_mp: app.get_bench_target_mp(),
        bench_w: app.get_bench_w(),
        bench_sub_fps: app.get_bench_sub_fps(),
        bench_super_fps: app.get_bench_super_fps(),
        bench_fullres_fps: app.get_bench_fullres_fps(),
        bench_full_gpu: app.get_bench_full_gpu(),
        // v0.8.82: provenance rides with the record — written by the same drain that wrote the fps.
        bench_synthetic: app.get_bench_synthetic(),
        bench_synth_mp: app.get_bench_synth_mp(),
        // v0.9.23 (one-pool): the serial per-decode latencies from the single live source (the
        // GPU-memo pattern — drain_bench writes it, boot seeds it), so a rebuild can't drop them.
        bench_sub_lat_ms: bench_lat_snapshot().sub_ms,
        bench_super_lat_ms: bench_lat_snapshot().super_ms,
        // v0.9.60 (W2-5c): the run's provenance, from its own live source for the same reason.
        bench_src_fmt: bench_prov_snapshot().src_fmt,
        bench_pool_w: bench_prov_snapshot().pool_w as i32,
        // v0.8.174 (F2c): …and so does the Full tier's real probe size, off the property the same
        // drain writes, so the clamp caption survives a restart instead of the number outliving it.
        bench_full_probe_res: app.get_bench_clamp_res(),
        // B4: stamp the current schema only when a result actually exists, so old decode-only saves
        // (and fresh, never-benched installs) stay at 0 and are discarded / ignored on the next load.
        bench_ver: if app.get_benchmarked() { crate::browse_limits::BENCH_SCHEMA_VER } else { 0 },
        zoom_always_sharp: app.get_zoom_always_sharp(),
        keybinds: keymap.iter().map(|(k, v)| (k.clone(), v.clone())).collect(),
        last_dir: last_dir.to_string(),
        roi_hi_res: app.get_roi_hi_res(),
        res_limit: app.get_res_limit(),
        // v0.8.100 (A4 / design-sweep O31): normally the live gamut. When a boot failure dropped a
        // Custom session to the sRGB fallback, `custom-icc-hold-gamut` holds the SELECTION (4) so the
        // settings file doesn't quietly downgrade the photographer's choice to sRGB while his profile
        // is temporarily missing — the next launch's retry then restores the whole setup. Any
        // explicit gamut pick clears the hold to -1 (set_output_gamut), so a real choice always wins.
        // v0.8.107: the hold-vs-live choice is `persisted_output_gamut` now, so the per-display
        // migration reads the SAME number this writer persists (see that fn's doc).
        output_gamut: persisted_output_gamut(
            app.get_custom_icc_hold_gamut(),
            app.get_output_gamut(),
        ),
        // NEVER dropped on a load failure (A4): the remembered path outlives an unavailable profile.
        custom_icc_path: app.get_custom_icc_path().to_string(),
        custom_icc_description: app.get_custom_icc_description().to_string(),
        // v0.8.107: the per-display map, exactly as the caller holds it. The ACTIVE display's entry
        // is kept in step with the two scalars above by `sync_active_display_entry`, called from the
        // `on_set_output_gamut` chokepoint — so this writer never has to know which display is live.
        // Entries are inserted only when non-default, so this serializes `{}` on an untouched install.
        //
        // v0.8.109 (the TWINS ruling): …minus the SESSION-ONLY keys. A `twin:` key is a positional
        // discriminator for two interchangeable panels, so persisting it would mean a rearrangement
        // swaps two monitors' saved calibrations (V15, the RED). It stays live in memory for the
        // session — the card edits it, the active display installs from it, the legacy scalars
        // mirror it — and simply never reaches disk. ONE chokepoint, because every save path in the
        // app goes through this writer.
        display_colors: display_colors
            .iter()
            .filter(|(k, _)| !is_session_only_key(k))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect(),
        display_colors_migrated,
        wm_type: app.get_wm_type(),
        wm_image_path: wm_image_path.to_string(),
        wm_text: app.get_wm_text().to_string(),
        wm_text_color: app.get_wm_text_color(),
        wm_font: app.get_wm_font().to_string(),
        wm_opacity_tier: app.get_wm_opacity_tier(),
        wm_size_tier: app.get_wm_size_tier(),
        wm_opacity_pct: app.get_wm_opacity_pct(),
        wm_size_pct: app.get_wm_size_pct(),
        out_quality_custom: app.get_out_quality_custom(),
        wm_pos_x: app.get_wm_pos_x(),
        wm_pos_y: app.get_wm_pos_y(),
        out_long: app.get_out_long(),
        out_quality_tier: app.get_out_quality_tier(),
        // v1.0.0-rc EXPORT FORMAT (F3): the Seg's int, back through the enum's own translation.
        out_format: falcon_decode::WebFormat::from_index(app.get_out_format()),
        web_name_suffix: app.get_wm_append_preset_name(), // v0.8.187 (W1 i)
        watermark_presets: presets.to_vec(),
        // The copy-priority model IS the source of truth (mutated in place by the tick/move callbacks);
        // snapshot it back so the ~1 s periodic save + final flush persist any re-rank / tick.
        copy_prefs: {
            let m = app.get_copy_pref_model();
            (0..m.row_count())
                .filter_map(|i| m.row_data(i))
                .map(|r| CopyPref { mode: r.mode as u8, enabled: r.enabled })
                .collect()
        },
        last_viewed: last_viewed.to_vec(),
        // v0.8.11 (F3 / #16): the resume-position cap. The in-memory last_viewed is already kept ≤ cap
        // (lru_upsert + the cap-change callbacks), so no trim is needed here.
        resume_cap_tier: app.get_resume_cap_tier(),
        resume_cap_custom: app.get_resume_cap_custom(),
        // v0.8.27: filmstrip drag-up compare cone (± degrees) — persisted straight off the Slint
        // property like dev_hud; the DEVELOPER CustomSeg writes it, the classifier reads it live.
        film_drag_cone_deg: app.get_film_cone_deg(),
        // v0.8.33 (M8): immersive reveal linger — persisted straight off the Slint property (the
        // DEVELOPER CustomSeg writes it; step_immersive_reveal reads it live each tick).
        reveal_linger_sec: app.get_reveal_linger_sec(),
        // v0.8.41: the memoized GPU pick — from the single live source (above). save_settings re-stamps it
        // at the choke point, so even a Settings built elsewhere can't persist memo-less.
        gpu_backend: memo.backend,
        gpu_adapter: memo.adapter,
        // v0.8.43: the DEVELOPER GPU-backend pin is a NORMAL user setting — read straight off the Seg
        // (0 Auto/1 Vulkan/2 DX12). The timing table is boot-scoped like the memo (from the live source);
        // save_settings re-stamps it at the choke point, so a rebuild here can't drop it.
        gpu_backend_override: sel_to_override(app.get_gpu_backend_sel()),
        gpu_backend_timings: memo.timings,
        // v0.8.49: sort persistence — the global last-used spec + folder MRU ride in like last_viewed;
        // the cap pair reads straight off the Slint properties (the Settings card's CustomSeg).
        sort_last_used: sort_last_used.to_string(),
        sort_folders: sort_folders.to_vec(),
        panel_folders: panel_folders.to_vec(), // v0.8.89
        sort_cap_tier: app.get_sort_cap_tier(),
        sort_cap_custom: app.get_sort_cap_custom(),
        // v0.8.65 (C3/H5): geometry memory — the toggle straight off its Slint property (the
        // motion_ui pattern); the rect from the single live latch (the GPU-memo pattern), and ONLY
        // while the toggle is ON, so an OFF install serializes NO geometry keys (skip_serializing_if).
        remember_geometry: app.get_remember_geometry(),
        win_geom: if app.get_remember_geometry() { win_geom_snapshot() } else { None },
        // Persist the user's splitter choice, not a temporary narrow-window fit. Retaining
        // the JSON key preserves existing explicit two-, three- and wider-column preferences.
        grid_open: app.get_grid_open(),
        grid_dock_w: app.get_grid_preferred_w(),
        film_visible: app.get_film_visible(),
        // v0.8.67 (D): the welcome panel's shown-once latch — straight off its Slint property (the
        // motion_ui pattern). v0.8.76: the property goes TRUE at BOOT (persist-at-show via
        // `onboarding_boot` — an exit with the panel still open used to flush false and the
        // welcome returned every launch); the `changed welcome-open` close observer stays as a
        // redundant belt-and-braces latch.
        onboarding_shown: app.get_onboarding_shown(),
        xmp_sync_ratings: app.get_xmp_sync(), // v0.8.69 (E/H2): persist the live toggle off its Slint property (like same_key_clear)
        // v0.8.92 (L25): every save from this build is new-schema — the marker makes a persisted
        // `info_open: false` mean the deliberate Settings fully-off (the old-schema migration in
        // load_settings then never re-fires). The transient boot signal is never persisted.
        info_open_v2: true,
        info_min_boot: false,
        // v0.9.16 (Round B, Mac): the first-launch popup latch — straight off its Slint property.
        // v0.9.20: the property goes TRUE at BOOT (persist-at-show via `assoc_boot`) the moment
        // the popup is armed-or-opened; the `changed assoc-prompt-open` close observer stays as a
        // redundant belt-and-braces latch (the onboarding_shown pattern exactly).
        assoc_prompt_shown: app.get_assoc_prompt_shown(),
        distinct_raw_icons: app.get_distinct_raw_icons(),
        // v0.9.16 (Round B, Mac): the nine captured incumbents from the single live slot (the
        // GPU-memo pattern). All-None on Windows / untouched installs → NO keys serialised.
        assoc_prev_default_jpeg: assoc_prev[0].clone(),
        assoc_prev_default_png: assoc_prev[1].clone(),
        assoc_prev_default_tiff: assoc_prev[2].clone(),
        assoc_prev_default_heic: assoc_prev[3].clone(),
        assoc_prev_default_webp: assoc_prev[4].clone(),
        assoc_prev_default_gif: assoc_prev[5].clone(),
        assoc_prev_default_bmp: assoc_prev[6].clone(),
        assoc_prev_default_jxl: assoc_prev[7].clone(),
        assoc_prev_default_raw: assoc_prev[8].clone(),
        panels_migrated_boot: false, // v0.8.97: transient — a rebuilt Settings never re-signals a migration
        modes_migrated_boot: false, // 2026-10-26: the same, for the mode migration
        // v0.8.97: the floating-panels LAUNCH PREFERENCE + the develop panel's own open flag, both
        // straight off their Slint properties (the motion_ui pattern). `panels_default` is written
        // ONLY by the Settings seg — no live panel control touches it — which is what keeps the
        // highlight showing a preference instead of drifting with the panels. Every save from this
        // build is new-schema, so `migrate_panels_default` never re-derives over the user's pick.
        panels_default: app.get_panels_default(),
        panels_default_v1: true,
        raw_open: app.get_raw_open(),
    }
}

/// v0.8.76: the welcome/onboarding boot decision — `(open_panel, latch_now)`. The shown-once
/// latch persists AT SHOW, not at close: latching only in the `.slint` close observer meant an
/// exit with the panel still open (the owner's repro: launch → see it → Windows restart) flushed
/// `shown=false` and the welcome returned on every launch.
/// - `false → (true,  true)`: first primary launch — open the panel AND latch (+ persist) now.
/// - `true  → (false, false)`: already shown — stay closed, nothing to latch.
///   In BOTH arms the live `onboarding-shown` property ends up true (`shown_in_settings || latch_now`),
///   so every save path from boot onward persists true; the panel this boot opened still shows
///   because `welcome-open` is computed from the pre-flip SETTINGS value (the first tuple slot).
pub(crate) fn onboarding_boot(shown_in_settings: bool) -> (bool, bool) {
    (!shown_in_settings, !shown_in_settings)
}

/// v0.9.20: the Mac assoc popup's boot decision — `(arm_now, open_at_boot, latch_now)`. Mirrors
/// `onboarding_boot`'s persist-at-show contract: the shown-once latch persists the moment the
/// popup is COMMITTED to showing this session (armed or opened), not at close — latching only at
/// close let an exit before the popup ever actually appeared (welcome/any panel still up, or a
/// hard kill right after boot) flush `shown=false`, and it resurrected on a later launch even
/// though this session had already armed/opened it. Takes the PRE-FLIP persisted settings values
/// (never the live properties, which this call may itself be about to force true).
/// - `assoc_shown_in_settings` true → `(false, false, false)`: already shown, no-op, regardless
///   of `onboarding_shown_in_settings`.
/// - not yet shown, `onboarding_shown_in_settings` true (welcome already shown in a prior launch)
///   → `(false, true, false → true)`: the popup opens DIRECTLY at boot (idle by construction — no
///   panel is up before app.run()); it WILL show this session, so latch now.
/// - not yet shown, `onboarding_shown_in_settings` false (welcome shows first this launch)
///   → `(true, false, true)`: the popup ARMS (the idle-gated `changed modal-open` .slint observer
///   opens it once the welcome — and any panel it closes into — clears); it WILL show this
///   session (eventually), so latch now too. Accepted edge (the onboarding_boot precedent): quit
///   before the welcome closes and the popup never actually appears on screen → the latch is
///   already persisted → it never shows on a later launch either ("at most once", never twice —
///   the owner's contract direction).
#[cfg(any(target_os = "macos", test))] // pinned by tests on every host
pub(crate) fn assoc_boot(onboarding_shown_in_settings: bool, assoc_shown_in_settings: bool) -> (bool, bool, bool) {
    if assoc_shown_in_settings {
        (false, false, false)
    } else if onboarding_shown_in_settings {
        (false, true, true)
    } else {
        (true, false, true)
    }
}

/// v0.8.121 (Round-B fix F7 = audit A11): the CONTROLS capture's refusal for a RESERVED key.
///
/// The refusal is on the key CLASS (`BASIC_TOKENS`), never on what the key is currently bound to —
/// so a CONTROLS action can never take one of these keys, whatever the user does under BASIC
/// SHORTCUTS. The old sentence ("<key> is a basic shortcut — rebind it under BASIC SHORTCUTS")
/// therefore signposted a round trip that cannot succeed, in the same inline warn slot whose OTHER
/// occupant ("<key> is taken by “{holder}”") has exactly that recovery. This one states the limit
/// and names what to press instead.
///
/// Composed STRICTLY from the caller's token list so the sentence and `BASIC_TOKENS` cannot drift:
/// `ORDER` only decides the reading order of tokens that are actually PRESENT, and a token this
/// function has never heard of is appended verbatim rather than silently dropped. Pure —
/// table-tested.
///
/// v0.8.122 (M3 = the v0.8.121 verify's diff finding): the sentence used to collapse Left/Right
/// into "the arrow keys" via a hardcoded `ARROWS` list that also contained Up and Down — keys that
/// are NOT in `BASIC_TOKENS` and are refused by the PUA path instead. So the refusal named a
/// restriction the caller had not asked for, a small recurrence of the names-something-that-is-not-
/// true class this round exists to close. Nothing is folded now: whatever the caller passes is what
/// the sentence lists, in `ORDER`'s reading order (Left/Right joined it so their position is a
/// decision rather than an accident of the append loop).
pub(crate) fn reserved_token_refusal(tokens: &[&str]) -> String {
    // The order the sentence reads in — Space first, the key this refusal is met with most.
    const ORDER: &[&str] = &["Space", "Tab", "Del", "Home", "End", "Left", "Right"];
    let mut items: Vec<String> = ORDER
        .iter()
        .filter(|d| tokens.contains(*d))
        .map(|d| (*d).to_string())
        .collect();
    for t in tokens {
        if !ORDER.contains(t) && !items.iter().any(|i| i.as_str() == *t) {
            items.push((*t).to_string());
        }
    }
    // The keys as drawn (a language pack names them); the list joins and the sentence are each one
    // message, so a pack orders them its own way.
    let names: Vec<&str> = items.iter().map(|t| key_token_name(t)).collect();
    match names.as_slice() {
        [] => i18n::tr("That key is reserved for BASIC SHORTCUTS — use a letter or a digit here.").to_string(),
        [key] => tr_format!("{key} is reserved for BASIC SHORTCUTS — use a letter or a digit here.", key = key),
        [first, middle @ .., last] => {
            let mut list = (*first).to_string();
            for key in middle {
                list = tr_format!("{list}, {key}", list = list, key = key);
            }
            tr_format!(
                "{keys} are reserved for BASIC SHORTCUTS — use a letter or a digit here.",
                keys = tr_format!("{list} and {key}", list = list, key = last)
            )
        }
    }
}

/// Stamp the boot-scoped GPU memo fields onto a `Settings` before it is serialised — the ONE place that
/// owns the memo→JSON attachment. Pure over (settings, memo) so a test can prove a memo-less input can
/// NEVER serialise memo-less while a memo is live. `save_settings` (the choke point) calls it.
fn stamp_gpu_memo(s: &Settings, memo: &GpuMemo) -> Settings {
    let mut out = s.clone();
    out.gpu_backend = memo.backend.clone();
    out.gpu_adapter = memo.adapter.clone();
    out.gpu_backend_timings = memo.timings.clone(); // v0.8.43: the auto-tune table rides the same choke point
    out
}
/// Serialise a settings payload WITH the live memo stamped — the exact bytes `save_settings` enqueues.
/// Split out (pure) so the memo-attachment invariant is unit-testable without a `MainWindow`.
pub(super) fn settings_payload(s: &Settings, memo: &GpuMemo) -> Result<Vec<u8>, serde_json::Error> {
    serde_json::to_string_pretty(&stamp_gpu_memo(s, memo)).map(String::into_bytes)
}

#[cfg(test)]
#[path = "settings_file_tests.rs"]
mod tests;
