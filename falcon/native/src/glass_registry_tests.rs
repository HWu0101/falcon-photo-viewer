//! THE GLASS REGISTRY (the clean-up's steps 1.2 and 1.3, 23 November 2026; `glass_registry.rs`): its ids against the markup's
//! constants, its table against the window's paint order, a host's report in the frame it mounts and in the frame it
//! moves, a gone host's stale report, `fits` following a slot write in the same frame, an equal slot row left unwritten,
//! one host an id (a rule of the markup's source), and the scene the table gives (every surface of it a host on the registry).
//! Rig rows (Slint's testing backend, no window, no GPU). Each row names the edit that makes it fail.

use std::rc::Rc;

use i_slint_core::item_tree::ItemRc;
use slint::{ComponentHandle, Model, ModelExt};

use crate::glass_backdrop::{self, DSurface, Surface};
use crate::glass_registry::{self, GlassId, TABLE};
use crate::glass_trial::{self, TrialValues};
use crate::glass_wire_tests::{items_with_id, panels, review_rows};
use crate::test_rig::{bare, boot, find, flush, frame, rect};
use crate::test_source::{block, block_from, code_lines, name_at, slint_sources};
use crate::ui;

/// Each id's glass picture (its element id), the host's own or its shell's.
const PICTURES: [(GlassId, &str); 47] = [
    (GlassId::CompareA, "MainWindow::glassca"),
    (GlassId::CompareB, "MainWindow::glasscb"),
    (GlassId::CompareBar, "MainWindow::glasscbar"),
    (GlassId::NoteStage, "MainWindow::glassnote"),
    (GlassId::InfoStub, "MainWindow::infostub / CornerStub::dpicture"),
    (GlassId::Info, "MainWindow::glassdinfo"),
    (GlassId::RightPill, "MainWindow::glassdrpill"),
    (GlassId::NoteFs, "MainWindow::glassfsnote"),
    (GlassId::ZoomControls, "MainWindow::glasszoom"),
    (GlassId::ZoomNavigator, "MainWindow::glassnavigator"),
    (GlassId::LibraryHeading, "RollStage::glasshead"),
    (GlassId::LibraryLine, "RollStage::glassline"),
    (GlassId::LibraryNote, "RollStage::glassdates"),
    (GlassId::LibraryBar, "RollStage::glassbar"),
    (GlassId::LibraryLevels, "RollStage::glasslevels"),
    (GlassId::Settings, "MainWindow::glassset"),
    (GlassId::Sections, "MainWindow::glasssecj"),
    (GlassId::Speed, "MainWindow::glassspd"),
    (GlassId::Review, "MainWindow::selwrap / ReviewPanel::glasssel"),
    (GlassId::Jump, "MainWindow::selwrap / ReviewPanel::glassjump"),
    (GlassId::RollJump, "RollJumpLayer::glassrolljump"),
    (GlassId::FoldersPanel, "MainWindow::fpwrap / FoldersPanel::glassfp"),
    (GlassId::Toast, "MainWindow::glasstoast"),
    (GlassId::Events, "MainWindow::glassev"),
    (GlassId::Confirm, "MainWindow::cfhost / ModalLayer::picture"),
    (GlassId::RotReminder, "MainWindow::rothost / ModalLayer::picture"),
    (GlassId::Export, "MainWindow::exov / ModalLayer::picture"),
    (GlassId::Welcome, "MainWindow::welhost / ModalLayer::picture"),
    (GlassId::AssocPrompt, "MainWindow::aschost / ModalLayer::picture"),
    (GlassId::UpdatePrompt, "MainWindow::updhost / ModalLayer::picture"),
    // The floating EXIF panels: one element a row of the `for`, the row's own in tree order (`nth`).
    (GlassId::FloatExif0, "MainWindow::glassfx"),
    (GlassId::FloatExif1, "MainWindow::glassfx"),
    (GlassId::FloatExif2, "MainWindow::glassfx"),
    (GlassId::FloatExif3, "MainWindow::glassfx"),
    (GlassId::Preview, "MainWindow::glassprev"),
    (GlassId::PhotoMenu, "MainWindow::ctxmenu / MenuPanel::picture"),
    (GlassId::TileMenu, "MainWindow::sctxmenu / MenuPanel::picture"),
    (GlassId::LanguageList, "MainWindow::langmenu / MenuPanel::picture"),
    (GlassId::SortMenu, "MainWindow::sortmenu / MenuPanel::picture"),
    (GlassId::RowMenu, "MainWindow::rowmenu / MenuPanel::picture"),
    (GlassId::RowList, "MainWindow::rowlist / MenuPanel::picture"),
    (GlassId::FontPicker, "MainWindow::fonthost / ModalLayer::picture"),
    (GlassId::PresetDel, "MainWindow::pdhost / ModalLayer::picture"),
    (GlassId::DisplayDel, "MainWindow::ddhost / ModalLayer::picture"),
    (GlassId::MeterTip, "MainWindow::glassmtip"),
    (GlassId::About, "MainWindow::abthost / ModalLayer::picture"),
    (GlassId::Tip, "MainWindow::glasstip"),
];

/// Each id's surface as drawn (its element id), the rectangle its spot reports.
const DRAWN: [(GlassId, &str); 47] = [
    (GlassId::CompareA, "MainWindow::pinlabel-a"),
    (GlassId::CompareB, "MainWindow::pinlabel-b"),
    (GlassId::CompareBar, "MainWindow::ctlbar"),
    (GlassId::NoteStage, "MainWindow::csnote"),
    (GlassId::InfoStub, "MainWindow::infostub"),
    (GlassId::Info, "MainWindow::exifpanel"),
    (GlassId::RightPill, "MainWindow::grpill"),
    (GlassId::NoteFs, "MainWindow::fsnotebox"),
    (GlassId::ZoomControls, "MainWindow::zpopup"),
    (GlassId::ZoomNavigator, "MainWindow::znavpanel"),
    (GlassId::LibraryHeading, "RollStage::floathead"),
    (GlassId::LibraryLine, "RollStage::dateline"),
    (GlassId::LibraryNote, "RollStage::datenote"),
    (GlassId::LibraryBar, "RollStage::bottombar"),
    (GlassId::LibraryLevels, "RollStage::levelsbar"),
    (GlassId::Settings, "MainWindow::setpanel"),
    (GlassId::Sections, "MainWindow::secjump"),
    (GlassId::Speed, "MainWindow::spdpanel"),
    (GlassId::Review, "MainWindow::selwrap / ReviewPanel::selpanel"),
    (GlassId::Jump, "MainWindow::selwrap / PhotoJump::card"),
    (GlassId::RollJump, "PhotoJump::card"),
    (GlassId::FoldersPanel, "MainWindow::fpwrap / FoldersPanel::fppanel"),
    (GlassId::Toast, "MainWindow::toastcard"),
    (GlassId::Events, "MainWindow::evpanel"),
    (GlassId::Confirm, "MainWindow::cfhost / ModalHost::card"),
    (GlassId::RotReminder, "MainWindow::rothost / ModalHost::card"),
    (GlassId::Export, "MainWindow::dlgexp"),
    (GlassId::Welcome, "MainWindow::welhost / ModalHost::card"),
    (GlassId::AssocPrompt, "MainWindow::aschost / ModalHost::card"),
    (GlassId::UpdatePrompt, "MainWindow::updhost / ModalHost::card"),
    (GlassId::FloatExif0, "MainWindow::fxp"),
    (GlassId::FloatExif1, "MainWindow::fxp"),
    (GlassId::FloatExif2, "MainWindow::fxp"),
    (GlassId::FloatExif3, "MainWindow::fxp"),
    (GlassId::Preview, "MainWindow::hprev"),
    (GlassId::PhotoMenu, "MainWindow::ctxmenu / MenuPanel::panel"),
    (GlassId::TileMenu, "MainWindow::sctxmenu / MenuPanel::panel"),
    (GlassId::LanguageList, "MainWindow::langmenu / MenuPanel::panel"),
    (GlassId::SortMenu, "MainWindow::sortmenu / MenuPanel::panel"),
    (GlassId::RowMenu, "MainWindow::rowmenu / MenuPanel::panel"),
    (GlassId::RowList, "MainWindow::rowlist / MenuPanel::panel"),
    (GlassId::FontPicker, "MainWindow::dlgfont"),
    (GlassId::PresetDel, "MainWindow::pdhost / ModalHost::card"),
    (GlassId::DisplayDel, "MainWindow::ddhost / ModalHost::card"),
    (GlassId::MeterTip, "MainWindow::cmtip"),
    (GlassId::About, "MainWindow::about-card"),
    (GlassId::Tip, "MainWindow::tiplayer"),
];

fn constant(app: &ui::MainWindow, id: GlassId) -> i32 {
    let g = app.global::<ui::GlassIds>();
    match id {
        GlassId::CompareA => g.get_compare_a(),
        GlassId::CompareB => g.get_compare_b(),
        GlassId::CompareBar => g.get_compare_bar(),
        GlassId::NoteStage => g.get_note_stage(),
        GlassId::InfoStub => g.get_info_stub(),
        GlassId::Info => g.get_info(),
        GlassId::RightPill => g.get_right_pill(),
        GlassId::NoteFs => g.get_note_fs(),
        GlassId::ZoomControls => g.get_zoom_controls(),
        GlassId::ZoomNavigator => g.get_zoom_navigator(),
        GlassId::LibraryHeading => g.get_library_heading(),
        GlassId::LibraryLine => g.get_library_line(),
        GlassId::LibraryNote => g.get_library_note(),
        GlassId::LibraryBar => g.get_library_bar(),
        GlassId::LibraryLevels => g.get_library_levels(),
        GlassId::Settings => g.get_settings(),
        GlassId::Sections => g.get_sections(),
        GlassId::Speed => g.get_speed(),
        GlassId::Review => g.get_review(),
        GlassId::Jump => g.get_jump(),
        GlassId::RollJump => g.get_roll_jump(),
        GlassId::FoldersPanel => g.get_folders_panel(),
        GlassId::Toast => g.get_toast(),
        GlassId::Events => g.get_events(),
        GlassId::Confirm => g.get_confirm(),
        GlassId::RotReminder => g.get_rotation_reminder(),
        GlassId::Export => g.get_export(),
        GlassId::Welcome => g.get_welcome(),
        GlassId::AssocPrompt => g.get_assoc_prompt(),
        GlassId::UpdatePrompt => g.get_update_prompt(),
        GlassId::FloatExif0 => g.get_float_exif_0(),
        GlassId::FloatExif1 => g.get_float_exif_1(),
        GlassId::FloatExif2 => g.get_float_exif_2(),
        GlassId::FloatExif3 => g.get_float_exif_3(),
        GlassId::Preview => g.get_preview(),
        GlassId::PhotoMenu => g.get_photo_menu(),
        GlassId::TileMenu => g.get_tile_menu(),
        GlassId::LanguageList => g.get_language_list(),
        GlassId::SortMenu => g.get_sort_menu(),
        GlassId::RowMenu => g.get_row_menu(),
        GlassId::RowList => g.get_row_list(),
        GlassId::FontPicker => g.get_font_picker(),
        GlassId::PresetDel => g.get_preset_delete(),
        GlassId::DisplayDel => g.get_display_forget(),
        GlassId::MeterTip => g.get_meter_tip(),
        GlassId::About => g.get_about(),
        GlassId::Tip => g.get_tip(),
    }
}

/// The row of the `for` a floating EXIF panel's id names (0 for every other id: its element is its host's only one).
fn nth(id: GlassId) -> usize {
    match id {
        GlassId::FloatExif1 => 1,
        GlassId::FloatExif2 => 2,
        GlassId::FloatExif3 => 3,
        _ => 0,
    }
}

/// Where the floating EXIF panels open (window px): row k at the k-th place, `at` moving them all.
fn float_places(at: f32) -> [(f32, f32); 4] {
    [(at - 200.0, 120.0), (at + 200.0, 160.0), (at - 200.0, 480.0), (at + 200.0, 520.0)]
}

/// The Review panel with a long list and its jump list's entries, held open (`dbg-jumplist`), as `glass_wire_tests`'
/// lane H rows open it.
fn review_with_jump(app: &ui::MainWindow) {
    app.set_sel_open(true);
    crate::review_rows_tests::show_whole_list(app, review_rows(300));
    frame(app);
    let picks = crate::support::jump_rows(300, app.get_review_jump_n().max(0) as usize);
    app.set_review_jump_rows(slint::ModelRc::new(slint::VecModel::from(picks.iter().map(|&r| r as i32).collect::<Vec<i32>>())));
    crate::review_rows_tests::show_jump_entries(app);
    app.set_dbg_jumplist(true);
}

fn wait(ms: u64) {
    i_slint_backend_testing::mock_elapsed_time(std::time::Duration::from_millis(ms));
    flush();
}

/// A window with the new glass and the big panels' glass on, as the lane H rows set it.
fn glass_app() -> ui::MainWindow {
    let app = boot(1400.0, 900.0);
    app.set_empty_state(false);
    app.set_glass_on(true);
    app.set_glass_big(true);
    app.set_glass_under(2);
    app
}

/// Opens the host of `id` where a person would (the menus as `glass_wire_tests` opens them; the tooltip from a host
/// at (`at`, 0), the title bar's line). `at` moves the place it opens at (the menus, the tooltips, the hover preview), or
/// past 400 changes what moves it (the notes' words, the info panel's view, the right pill's pin).
fn open(app: &ui::MainWindow, id: GlassId, at: f32) {
    let note = |app: &ui::MainWindow| {
        app.set_cs_note(if at > 400.0 { "Adobe RGB, converted to the display's own profile for viewing".into() } else { "Adobe RGB".into() });
        app.set_cs_hover(true);
    };
    match id {
        // A/B Compare, as `glass_wire_tests` enters it (its three pieces mount together).
        GlassId::CompareA | GlassId::CompareB | GlassId::CompareBar => {
            app.set_info_open(false);
            app.set_compare(true);
            app.set_name_a("IMG_1017.JPG".into());
            app.set_name_b("IMG_1018.JPG".into());
        }
        GlassId::NoteStage => {
            // The develop pill first: the edges of its mount clear a note's hover.
            app.set_raw_open(true);
            app.set_raw_min(false);
            flush();
            note(app);
        }
        GlassId::Info => {
            crate::glass_wire_tests::open_info(app, if at > 400.0 { 1 } else { 2 }, 12);
        }
        // The right pill in A/B Compare (the panel minimised), its pin moving its end.
        GlassId::RightPill => {
            app.set_compare(true);
            app.set_glass_pills(true);
            app.set_info_open(true);
            app.set_info_min(true);
            app.set_glass_pin(at > 400.0);
            flush();
            wait(400);
        }
        GlassId::ZoomControls | GlassId::ZoomNavigator => {
            app.set_raw_open(true);
            app.set_photo_ready(true);
            app.set_glass_pills(true);
            flush();
            if id == GlassId::ZoomControls { app.set_zoom_panel_open(true); }
            if id == GlassId::ZoomNavigator { app.set_navigator_pinned(true); }
            flush();
            wait(350);
        }
        GlassId::NoteFs => {
            // Fullscreen first: its edge clears a note's hover (`changed immersive`).
            app.set_immersive(true);
            app.set_glass_line_pin(true);
            flush();
            note(app);
        }
        // LGLASS: the Library's four surfaces, the Library shown: the floating heading as Rust hands
        // it over (past 400: the next slice's words, a wider box), the reading line (past 400: longer words), the note
        // after the tooltip's wait (past 400: with the line due, it stands above it), the bar (past 400: in Timeline, the
        // levels between its two switches).
        GlassId::LibraryHeading | GlassId::LibraryLine | GlassId::LibraryNote | GlassId::LibraryBar => {
            app.set_library_view(true);
            flush();
            frame(app);
            match id {
                GlassId::LibraryHeading => {
                    let s = app.window().scale_factor();
                    let name = if at > 400.0 { "2026-10-25 The next slice, a longer name" } else { "2026-10-24 Harbour" };
                    let y = ((app.get_under_top() + 8.0) * s).round() as i32;
                    app.set_roll_float(ui::RollFloat { name: name.into(), detail: "412 photos".into(), x: (16.0 * s) as i32, y, w: (1360.0 * s) as i32 });
                    app.set_roll_float_on(true);
                }
                GlassId::LibraryLine => {
                    let words = if at > 400.0 { "Reading dates: 18400 of about 240000 · a few minutes" } else { "Reading dates: 18400 of about 240000" };
                    app.set_roll_date_progress_text(words.into());
                    app.set_roll_date_progress_on(true);
                }
                GlassId::LibraryNote => {
                    app.set_roll_timeline(true);
                    if at > 400.0 {
                        app.set_roll_date_progress_on(true);
                    }
                    app.set_roll_putting_dates_in_order(true);
                    flush();
                    wait(800);
                }
                _ => app.set_roll_timeline(at > 400.0),
            }
        }
        // The upper bar: Timeline with Days in the smallest window (past 400: 40 px wider, so it stands elsewhere).
        GlassId::LibraryLevels => {
            app.window().set_size(slint::LogicalSize::new(if at > 400.0 { 600.0 } else { 560.0 }, 900.0));
            app.set_library_view(true);
            app.set_roll_levels_ready(4);
            app.set_roll_timeline(true);
            app.set_roll_timeline_level(1);
            flush();
            frame(app);
        }
        GlassId::RollJump => {
            app.set_library_view(true);
            app.set_roll_bar_vis(0.1);
            app.set_roll_jump_tiles(slint::ModelRc::new(slint::VecModel::from(vec![ui::SelTileRow::default(); 12])));
            app.set_roll_jump_labels(slint::ModelRc::new(slint::VecModel::from(vec![slint::SharedString::from("Folder"); 12])));
            app.set_dbg_jumplist(true);
            app.set_dbg_jump_entry(if at > 400.0 { 3 } else { -1 });
        }
        GlassId::Settings => app.set_settings_open(true),
        GlassId::Sections => {
            app.set_settings_open(true);
            app.set_dbg_jumplist(true);
        }
        GlassId::Speed => app.set_loading_open(true),
        GlassId::FoldersPanel => app.set_folders_panel_open(true),
        // The "i" stub: in A/B Compare (the real backdrop's), Today's layout, the opened panel minimised.
        GlassId::InfoStub => {
            open(app, GlassId::CompareA, at);
            app.set_glass_pills(false);
            crate::glass_wire_tests::open_info(app, 1, 8);
            app.set_info_min(true);
        }
        // The Review panel with a short list (past 400: a long one, its jump list's entries fed).
        GlassId::Review => {
            app.set_sel_open(true);
            crate::review_rows_tests::show_whole_list(app, review_rows(if at > 400.0 { 300 } else { 20 }));
        }
        // Its jump list held open (past 400: an entry held under the pointer, the card's Dock zoom).
        GlassId::Jump => {
            review_with_jump(app);
            app.set_dbg_jump_entry(if at > 400.0 { 3 } else { -1 });
        }
        // The floating EXIF panels up to this one's row, at places `at` moves.
        GlassId::FloatExif0 | GlassId::FloatExif1 | GlassId::FloatExif2 | GlassId::FloatExif3 => {
            panels(app, &float_places(at)[..=nth(id)]);
        }
        GlassId::Toast => {
            app.set_toast_text("Flagged — IMG_1017.JPG".into());
            app.set_toast_show(true);
            flush();
            wait(400);
        }
        GlassId::Events => app.set_notif_open(true),
        // The dialogs, each by its own door (the confirm dialog's copy sheet through `confirm-ask`, as the app asks it).
        GlassId::Confirm => crate::test_rig::ask_confirm(app, crate::confirm_dialog::ConfirmKind::CopyPicks),
        GlassId::RotReminder => app.set_rot_reminder_open(true),
        GlassId::Export => app.set_export_open(true),
        GlassId::Welcome => app.set_welcome_open(true),
        GlassId::AssocPrompt => app.set_assoc_prompt_open(true),
        GlassId::UpdatePrompt => app.set_update_prompt_open(true),
        GlassId::FontPicker => app.set_wm_font_open(true),
        GlassId::PresetDel => app.set_wm_del_confirm(0),
        GlassId::DisplayDel => app.set_display_del_confirm(true),
        GlassId::About => app.set_about_open(true),
        // The Review panel with its hover preview, as `glass_wire_tests` opens it, beside the tile at (_, `at` + 100).
        GlassId::Preview => {
            let (w, h) = crate::support::hover_card(1400.0, 900.0, 1.5, 1.0).card;
            app.set_hover_to_preview(true);
            app.set_sel_open(true);
            crate::review_rows_tests::show_whole_list(app, crate::glass_wire_tests::review_rows(20));
            app.set_sel_hover_cy(at + 100.0);
            app.set_sel_preview_w(w);
            app.set_sel_preview_h(h);
            app.set_sel_preview_shown(true);
        }
        GlassId::PhotoMenu => {
            app.set_ctx_x(at);
            app.set_ctx_y(120.0);
            crate::photo_menu::show(app, false);
        }
        GlassId::TileMenu => {
            app.set_sel_ctx_x(at);
            app.set_sel_ctx_y(200.0);
            crate::photo_menu::show(app, true);
        }
        GlassId::LanguageList => {
            let names: Vec<slint::SharedString> = ["English", "Deutsch", "Français", "日本語"].iter().map(|n| (*n).into()).collect();
            app.set_language_options(Rc::new(slint::VecModel::from(names)).into());
            app.set_language_menu_x(at);
            app.set_language_menu_y(240.0);
            app.set_language_menu_w(220.0);
            app.set_language_menu_open(true);
        }
        GlassId::SortMenu => {
            app.set_sort_menu_x(at);
            app.set_sort_menu_y(3.0);
            app.set_sort_open(true);
        }
        GlassId::RowMenu => {
            app.set_row_menu_x(at);
            app.set_row_menus_y(3.0);
            app.set_row_menu_open(true);
        }
        GlassId::RowList => {
            let rows: Vec<ui::TbCrumb> = ["Pictures", "D:"].iter().map(|n| ui::TbCrumb { text: (*n).into(), ..Default::default() }).collect();
            app.set_row_list_rows(Rc::new(slint::VecModel::from(rows)).into());
            app.set_row_list_x(at);
            app.set_row_menus_y(3.0);
            app.set_row_list_open(true);
        }
        GlassId::MeterTip => {
            app.set_cache_meter_tip("Cache: behind 4/9, ahead 12/20".into());
            app.set_cache_meter_cx(at);
            app.set_cache_meter_cy(47.0);
            app.set_cache_meter_hover(true);
        }
        GlassId::Tip => {
            let t = app.global::<ui::Tip>();
            t.set_cx(at);
            t.set_cy(0.0);
            t.set_text(if at > 600.0 { "Compare two photos side by side".into() } else { "Browse speed".into() });
            flush();
            wait(800);
        }
    }
}

fn close(app: &ui::MainWindow, id: GlassId) {
    match id {
        GlassId::CompareA | GlassId::CompareB | GlassId::CompareBar | GlassId::RightPill => app.set_compare(false),
        GlassId::NoteStage | GlassId::NoteFs => app.set_cs_hover(false),
        GlassId::ZoomControls => app.set_zoom_panel_open(false),
        GlassId::ZoomNavigator => app.set_navigator_pinned(false),
        GlassId::Info => app.set_info_open(false),
        GlassId::LibraryHeading => app.set_roll_float_on(false),
        GlassId::LibraryLine => app.set_roll_date_progress_on(false),
        GlassId::LibraryNote => app.set_roll_putting_dates_in_order(false),
        GlassId::LibraryBar => app.set_library_view(false),
        GlassId::LibraryLevels => app.set_roll_timeline(false),
        GlassId::RollJump => app.set_roll_bar_vis(1.0),
        GlassId::Settings => app.set_settings_open(false),
        GlassId::Sections => app.set_dbg_jumplist(false),
        GlassId::Speed => app.set_loading_open(false),
        GlassId::InfoStub => app.set_info_min(false),
        GlassId::Review => app.set_sel_open(false),
        GlassId::FoldersPanel => app.set_folders_panel_open(false),
        GlassId::Jump => app.set_dbg_jumplist(false),
        GlassId::FloatExif0 | GlassId::FloatExif1 | GlassId::FloatExif2 | GlassId::FloatExif3 => {
            panels(app, &[]);
        }
        GlassId::Toast => app.set_toast_show(false),
        GlassId::Events => app.set_notif_open(false),
        GlassId::Confirm => app.set_confirm_kind(0),
        GlassId::RotReminder => app.set_rot_reminder_open(false),
        GlassId::Export => app.set_export_open(false),
        GlassId::Welcome => app.set_welcome_open(false),
        GlassId::AssocPrompt => app.set_assoc_prompt_open(false),
        GlassId::UpdatePrompt => app.set_update_prompt_open(false),
        GlassId::FontPicker => app.set_wm_font_open(false),
        GlassId::PresetDel => app.set_wm_del_confirm(-1),
        GlassId::DisplayDel => app.set_display_del_confirm(false),
        GlassId::About => app.set_about_open(false),
        GlassId::Preview => app.set_sel_preview_shown(false),
        GlassId::MeterTip => app.set_cache_meter_hover(false),
        GlassId::PhotoMenu => app.set_ctx_open(false),
        GlassId::TileMenu => app.set_sel_ctx_open(false),
        GlassId::LanguageList => app.set_language_menu_open(false),
        GlassId::SortMenu => app.set_sort_open(false),
        GlassId::RowMenu => app.set_row_menu_open(false),
        GlassId::RowList => app.set_row_list_open(false),
        GlassId::Tip => app.global::<ui::Tip>().set_text("".into()),
    }
    flush();
}

fn drawn(app: &ui::MainWindow, id: GlassId) -> (f32, f32, f32, f32) {
    let (_, el) = DRAWN.iter().find(|(i, _)| *i == id).expect("every id is drawn");
    rect(find(app, el).get(nth(id)).unwrap_or_else(|| panic!("{el}: mounted")))
}

fn same(r: &ui::GlassRect, live: (f32, f32, f32, f32)) -> bool {
    let near = |a: f32, b: f32| (a - b).abs() < 1e-3;
    near(r.x, live.0) && near(r.y, live.1) && near(r.w, live.2) && near(r.h, live.3)
}

/// EVERY ID'S CONSTANT IN THE MARKUP IS ITS NUMBER IN RUST, and the lists Rust makes with the window hold one row an id.
///
/// FALSIFIER (run): swap `SortMenu` and `RowMenu` in the declaration of `GlassId`: the numbers drift from `GlassIds`.
/// Step 1.3, job C (run): swap `Review` and `Jump`: "Jump: `GlassIds.jump`".
#[test]
fn every_ids_constant_in_the_markup_is_its_number_in_rust() {
    let app = bare();
    for id in GlassId::ALL {
        assert_eq!(constant(&app, id), id.index() as i32, "{id:?}: `GlassIds.{}`", id.name());
    }
    let reg = app.global::<ui::GlassReg>();
    // Step 1.3, job C: the reports also hold a row for each of the photo-fed engine's own hosts (`SceneHost`).
    assert_eq!((reg.get_reports().row_count(), reg.get_slots().row_count()), (glass_registry::REPORTS, GlassId::ALL.len()), "one row an id in each list");
}

/// EVERY ID IS IN THE TABLE EXACTLY ONCE, AT ITS OWN NUMBER: the table's rows are the ids in their order, so the row of an
/// id is found by its number.
///
/// FALSIFIER: swap two of the table's rows (the Sort menu's and the row menu's), or give two rows one id.
#[test]
fn every_id_is_in_the_table_once_at_its_number() {
    assert_eq!(TABLE.iter().map(|r| r.id).collect::<Vec<_>>(), GlassId::ALL.to_vec(), "the table's rows, in the ids' order");
    for (k, id) in GlassId::ALL.into_iter().enumerate() {
        assert_eq!(id.index(), k, "{id:?}: its number is its place");
        assert_eq!(glass_registry::row(id).id, id, "{id:?}: its row");
    }
}

/// Every item of the window in tree order (the order Slint paints them), lazily made `if`s included once mounted.
fn tree(app: &ui::MainWindow) -> Vec<ItemRc> {
    fn walk(item: &ItemRc, out: &mut Vec<ItemRc>) {
        out.push(item.clone());
        let mut c = item.first_child();
        while let Some(ch) = c {
            walk(&ch, out);
            c = ch.next_sibling();
        }
    }
    frame(app);
    let root = i_slint_core::window::WindowInner::from_pub(app.window()).window_item_rc().expect("the window's root item");
    let mut out = Vec::new();
    walk(&root, &mut out);
    out
}

/// The hosts opened together for the paint order, each list one window: every id mounts in one (A/B Compare's three
/// pieces with the first), and the hosts that can show together share one (A/B Compare's pieces never show with the
/// colour space's notes, the right pill never with the opened panel, the stage's note never with the full-screen line's,
/// the hover preview never in A/B Compare or under a popup such as Settings; a dialog shows over the panels it is opened
/// from and under the title bar, which stays live above it, so with the title bar's menus, the meter's tooltip and the
/// tooltip; the font picker and the delete-preset confirmation over the export sheet, the forget-display confirmation
/// over Settings; the floating EXIF panels hide under a dialog; LGLASS: the Library's surfaces show together while
/// its dates are read (in a narrow window the upper bar with them), under Settings, the toast, the notifications panel and the tooltips).
const TOGETHER: [&[GlassId]; 18] = [
    &[
        GlassId::CompareA, GlassId::RightPill, GlassId::Settings, GlassId::Sections, GlassId::Speed, GlassId::Toast, GlassId::Events,
        GlassId::PhotoMenu, GlassId::TileMenu, GlassId::LanguageList, GlassId::SortMenu, GlassId::RowMenu, GlassId::RowList,
        GlassId::MeterTip, GlassId::Tip,
    ],
    &[GlassId::CompareA, GlassId::Info, GlassId::Settings, GlassId::Toast, GlassId::Events, GlassId::MeterTip, GlassId::Tip],
    &[GlassId::ZoomControls, GlassId::ZoomNavigator],
    &[GlassId::NoteStage, GlassId::Info, GlassId::Preview, GlassId::Tip],
    &[GlassId::NoteFs, GlassId::Settings, GlassId::Sections, GlassId::Speed, GlassId::Toast, GlassId::Events, GlassId::MeterTip, GlassId::Tip],
    &[GlassId::Toast, GlassId::Events, GlassId::Confirm, GlassId::MeterTip, GlassId::Tip],
    &[GlassId::RotReminder, GlassId::MeterTip, GlassId::Tip],
    &[GlassId::Export, GlassId::SortMenu, GlassId::FontPicker, GlassId::MeterTip, GlassId::Tip],
    &[GlassId::Export, GlassId::SortMenu, GlassId::PresetDel, GlassId::MeterTip, GlassId::Tip],
    &[GlassId::Welcome, GlassId::MeterTip, GlassId::Tip],
    &[GlassId::AssocPrompt, GlassId::MeterTip, GlassId::Tip],
    &[GlassId::UpdatePrompt, GlassId::MeterTip, GlassId::Tip],
    &[GlassId::Settings, GlassId::DisplayDel, GlassId::MeterTip, GlassId::Tip],
    &[GlassId::MeterTip, GlassId::About, GlassId::Tip],
    &[
        GlassId::LibraryHeading, GlassId::LibraryLine, GlassId::LibraryNote, GlassId::LibraryBar, GlassId::Settings, GlassId::Toast,
        GlassId::Events, GlassId::MeterTip, GlassId::Tip,
    ],
    // The upper bar of a narrow window, after the bar.
    &[GlassId::LibraryHeading, GlassId::LibraryLine, GlassId::LibraryNote, GlassId::LibraryBar, GlassId::LibraryLevels, GlassId::RollJump],
    // Stage 6: the Folders panel, under the toast, the notifications panel and the tooltips.
    &[GlassId::FoldersPanel, GlassId::Toast, GlassId::Events, GlassId::MeterTip, GlassId::Tip],
    // Step 1.3, job C: the "i" stub (in A/B Compare), the Review panel, its jump list, the four floating EXIF panels.
    &[
        GlassId::InfoStub, GlassId::Review, GlassId::Jump, GlassId::FloatExif0, GlassId::FloatExif1, GlassId::FloatExif2,
        GlassId::FloatExif3, GlassId::Tip,
    ],
];

/// THE TABLE'S ORDER IS THE WINDOW'S PAINT ORDER: with the hosts that can show together mounted at once, their glass
/// pictures stand in the item tree (the order Slint paints, so the order the hook reads the frame) in the table's order.
///
/// FALSIFIERS: Step 1.3 (run): list the stage's note after the right pill (the migration list's order) in
/// `GlassId`, `ALL` and `TABLE`: "NoteStage paints before the row above it". Job B (run): list the font picker, the two
/// delete confirmations and About before the hover preview (the old scene's order) in `GlassId`, `ALL` and `TABLE`:
/// "SortMenu paints before the row above it". Job C (run): the jump list's card before the Review panel in `GlassId`,
/// `ALL` and `TABLE`: "Review ... paints before the row above it".
#[test]
fn the_tables_order_is_the_windows_paint_order() {
    let mut seen = Vec::new();
    for together in TOGETHER {
        let app = glass_app();
        for &id in together {
            open(&app, id, 300.0);
        }
        let all = tree(&app);
        let mut last = None;
        for row in &TABLE {
            let (_, pic) = PICTURES.iter().find(|(i, _)| *i == row.id).expect("every id has a picture");
            let found = items_with_id(&app, pic);
            if !together.contains(&row.id) && found.len() <= nth(row.id) {
                continue;
            }
            // A floating EXIF panel's picture: one element a row of the `for`, its row's; every other: mounted once.
            if *pic == "MainWindow::glassfx" {
                assert!(found.len() > nth(row.id), "{pic}: its row's");
            } else {
                assert_eq!(found.len(), 1, "{pic}: mounted once");
            }
            let at = all.iter().position(|i| *i == found[nth(row.id)]).expect("in the tree");
            assert!(last.is_none_or(|l| l < at), "{:?} ({pic}) paints before the row above it in the table", row.id);
            last = Some(at);
            seen.push(row.id);
        }
    }
    for id in GlassId::ALL {
        assert!(seen.contains(&id), "{id:?}: mounted beside others in one of the windows");
    }
}

/// A HOST REPORTS IN THE FRAME IT MOUNTS AND IN THE FRAME IT MOVES: the rectangle in its row at that frame's start
/// (`BeforeRendering` reads it then) is the one it is drawn at, for every host: the speed popup, A/B Compare's pieces,
/// Settings, its section list, the toast, the notifications panel and the ten dialogs opened and then moved with the bars
/// gone (fullscreen), each menu, the hover preview and the meter's tooltip opened and then opened again elsewhere, the
/// tooltip shown and then re-labelled at another place, the notes re-worded, the info panel's view changed, the right
/// pill pinned. (The rig cannot hold a frame of the popup's slide in: `glass_wire_tests`.)
///
/// FALSIFIER (run): drop `GlassSpot`'s `changed geo` handler (only its `init` push): the speed popup's row says 168 px
/// of its 215 (its layout is not final at `init`), and a moved host's row keeps its first rectangle. Step 1.3 (run): put
/// the notifications panel's spot in its frame (`if root.notif-open : Rectangle`) instead of the panel: "Events:
/// reported" the frame's rectangle. Job B (run): put About's spot in its layer (`abthost`) instead of its card: "About:
/// reported" the layer's 1400 x 856.
#[test]
fn a_host_reports_in_the_frame_it_mounts_and_in_the_frame_it_moves() {
    for id in GlassId::ALL {
        let app = glass_app();
        open(&app, id, 300.0);
        frame(&app);
        let r = glass_registry::report(&app, id).rect;
        assert!(r.w > 0.0 && r.h > 0.0, "{id:?}: reported");
        assert!(same(&r, drawn(&app, id)), "{id:?}: reported {r:?}, drawn {:?}", drawn(&app, id));
        match id {
            GlassId::Speed
            | GlassId::CompareA
            | GlassId::CompareB
            | GlassId::CompareBar
            | GlassId::Settings
            | GlassId::Sections
            | GlassId::Toast
            | GlassId::Events
            | GlassId::Confirm
            | GlassId::RotReminder
            | GlassId::Export
            | GlassId::Welcome
            | GlassId::AssocPrompt
            | GlassId::UpdatePrompt
            | GlassId::FontPicker
            | GlassId::PresetDel
            | GlassId::DisplayDel
            | GlassId::About => app.set_immersive(true),
            // The "i" stub and the Review panel: the window made smaller (the stub stands in the stage's corner, the panel
            // fills the window's height).
            GlassId::InfoStub | GlassId::Review | GlassId::FoldersPanel | GlassId::ZoomControls | GlassId::ZoomNavigator => {
                app.window().set_size(slint::LogicalSize::new(1200.0, 800.0));
                flush();
            }
            GlassId::Tip => open(&app, id, 700.0),
            _ => open(&app, id, 520.0),
        }
        frame(&app);
        let moved = glass_registry::report(&app, id).rect;
        assert!(moved != r, "{id:?}: it moved");
        assert!(same(&moved, drawn(&app, id)), "{id:?}: moved, reported {moved:?}, drawn {:?}", drawn(&app, id));
    }
}

/// A GONE HOST'S STALE REPORT GIVES NO SURFACE: a menu that closed runs no code, so its row keeps its last rectangle, and
/// its mount condition is what takes it out of the scene (and out of the frost list); a hidden tooltip reports no size.
///
/// FALSIFIER (run): drop the mount condition from `glass_registry::Frame::spot` (`|| !(row.mounted)(self.app)`): the closed
/// menu is planned at its last rectangle.
#[test]
fn a_gone_hosts_stale_report_gives_no_surface() {
    let app = glass_app();
    open(&app, GlassId::SortMenu, 300.0);
    frame(&app);
    assert!(glass_trial::d_scene(&app).iter().any(|s| s.surf == Surface::SortMenu), "open: in the scene");
    close(&app, GlassId::SortMenu);
    frame(&app);
    let r = glass_registry::report(&app, GlassId::SortMenu).rect;
    assert!(r.w > 0.0 && r.h > 0.0, "closed: its row keeps its last rectangle ({r:?})");
    let d = glass_trial::d_scene(&app);
    assert!(d.iter().all(|s| s.surf != Surface::SortMenu), "closed: not in the scene ({d:?})");
    assert!(!glass_trial::d_legacy_frost(&d, &[]), "closed: no frost asked for");
    open(&app, GlassId::Tip, 300.0);
    frame(&app);
    assert!(glass_trial::d_scene(&app).iter().any(|s| s.surf == Surface::Tip), "shown: in the scene");
    close(&app, GlassId::Tip);
    frame(&app);
    assert_eq!(glass_registry::report(&app, GlassId::Tip).rect.w, 0.0, "hidden: the tooltip reports no size");
    assert!(glass_trial::d_scene(&app).iter().all(|s| s.surf != Surface::Tip), "hidden: not in the scene");
}

/// `fits` FOLLOWS A SLOT WRITE IN THE SAME FRAME: after the frame's start (the reports pushed) Rust writes the slot, as
/// in `BeforeRendering`, and the very next read of the surface's look, with no change handler run in between, has its
/// glass (the picture drawn, the panel without its fill); a slot for another rectangle or another id gives none.
///
/// FALSIFIER (run): make `GlassSpot.fits` a value its own change handler copies (`changed geo => { fits = ... }`): the
/// glass comes a frame late.
#[test]
fn fits_follows_a_slot_write_in_the_same_frame() {
    let app = glass_app();
    open(&app, GlassId::SortMenu, 300.0);
    frame(&app);
    let pic = "MainWindow::sortmenu / MenuPanel::picture";
    let opacity = || find(&app, pic).first().map_or(0.0, |e| e.computed_opacity());
    assert_eq!(opacity(), 0.0, "no slot: no glass");
    let r = glass_registry::report(&app, GlassId::SortMenu).rect;
    let slot = ui::GlassSlot { on: true, fx: r.x, fy: r.y, fw: r.w, fh: r.h, clip_w: 64, clip_h: 64, w: r.w, h: r.h, ..Default::default() };
    glass_registry::set_slot(&app, GlassId::RowMenu, slot.clone());
    assert_eq!(opacity(), 0.0, "another id's slot: no glass");
    glass_registry::set_slot(&app, GlassId::SortMenu, ui::GlassSlot { fw: r.w + 1.0, ..slot.clone() });
    assert_eq!(opacity(), 0.0, "a slot for another rectangle: no glass");
    glass_registry::set_slot(&app, GlassId::SortMenu, slot);
    assert_eq!(opacity(), 1.0, "its slot: its glass at the next read, no handler run");
}

/// AN EQUAL SLOT ROW IS NOT WRITTEN: `write_slots` with the rows as they stand notifies nothing (a written row would mark
/// every binding that reads the list), and a changed row is written.
///
/// FALSIFIER (run): write every row in `glass_registry::write_slots` whether it changed or not.
#[test]
fn an_equal_slot_row_is_not_written() {
    let app = glass_app();
    let slots = app.global::<ui::GlassReg>().get_slots();
    let tracker: std::pin::Pin<Box<i_slint_core::properties::PropertyTracker>> = Box::pin(Default::default());
    let read = || {
        tracker.as_ref().evaluate(|| {
            for id in GlassId::ALL {
                let _ = slots.row_data_tracked(id.index());
            }
        })
    };
    read();
    glass_registry::write_slots(&app, |row| glass_registry::slot(&app, row.id));
    assert!(!tracker.is_dirty(), "the rows as they stand: nothing written");
    let on = ui::GlassSlot { on: true, fw: 10.0, fh: 10.0, ..Default::default() };
    glass_registry::write_slots(&app, |row| if row.id == GlassId::Tip { on.clone() } else { ui::GlassSlot::default() });
    assert!(tracker.is_dirty(), "a changed row is written");
    assert_eq!(glass_registry::slot(&app, GlassId::Tip), on);
    read();
    glass_registry::write_slots(&app, |row| if row.id == GlassId::Tip { on.clone() } else { ui::GlassSlot::default() });
    assert!(!tracker.is_dirty(), "the same rows again: nothing written");
}

/// RULE: ONE HOST AN ID ("ONE HOST A SLOT, NEVER TWO", `glass_registry.rs`): every `GlassIds` constant is named by exactly
/// one `GlassSpot` in all the markup, straight in the spot's `id:` or through the one shell instance that hands its id
/// to the shell's own spot (or through the one instance of a component that hands its own input on to the shell, as
/// `PhotoMenu` does: the photo menu's two mounts; or, for a spot in a `for`, `GlassIds.<first> + <row>`: the run of ids
/// from the first that share its stem, the floating EXIF panels'), and the constants are exactly the ids Rust knows (the
/// table's and the photo-fed engine's own hosts', `SceneHost`).
///
/// Why no behaviour test: two hosts sharing an id behave like one while only one shows; the fault is a leaving host's
/// late push landing in the newcomer's row, an order of handlers the testing backend does not produce.
///
/// FALSIFIER (run): give the Sort menu's host `glass-id: GlassIds.photo-menu;` in main_window.slint. Step 1.3 (run): a
/// second `GlassSpot { id: GlassIds.preview; }` in the hover preview: "preview" named twice. Job B (run): give the welcome
/// panel's host `glass-id: GlassIds.confirm;` (through the dialog shell's spot): "confirm" named twice, "welcome" by none.
/// Job C (run): the magnifier stub's `glass-id: GlassIds.info-stub;`: "info-stub" named twice.
#[test]
fn every_id_is_named_by_one_glass_spot() {
    let ui = slint_sources();
    let element = |text: &str, name: &str| -> Vec<usize> {
        name_at(text, name)
            .filter(|&i| text[i + name.len()..].starts_with(" {") && !text[..i].ends_with("component "))
            .collect()
    };
    let binding = |body: &str, prop: &str| -> Option<String> {
        let key = format!("{prop}:");
        let at = name_at(body, &key).next();
        at.map(|i| body[i + key.len()..].split(';').next().unwrap_or("").trim().to_string())
    };
    // The code alone (a comment's example of a host is no host).
    let code: Vec<(String, String)> = ui.iter().map(|s| (s.rel.clone(), code_lines(&s.text).collect::<Vec<_>>().join("
"))).collect();
    let mut named = Vec::new();
    for (rel, text) in &code {
        for at in element(text, "GlassSpot") {
            let body = block_from(text, at);
            let id = binding(body, "id").unwrap_or_else(|| panic!("{rel}: a GlassSpot with no id"));
            if let Some(name) = id.strip_prefix("GlassIds.") {
                match name.split_once(" + ") {
                    Some((first, _row)) => {
                        let stem = first.trim_end_matches(|c: char| c.is_ascii_digit());
                        let run = GlassId::ALL.iter().map(|i| i.name()).filter(|n| n.strip_prefix(stem).is_some_and(|k| k.parse::<u32>().is_ok()));
                        named.extend(run.map(str::to_string));
                    }
                    None => named.push(name.to_string()),
                }
            } else if let Some(prop) = id.strip_prefix("root.") {
                // A shell's spot: the component that holds it, and every instance of that component.
                let decl = text[..at].rfind("export component ").expect("a shell's spot lies in a component");
                let shell = text[decl + "export component ".len()..].split_whitespace().next().expect("its name").to_string();
                // A shell inside a component that hands its own input on (`PhotoMenu`'s panel, `glass-id:
                // root.glass-id`): that component's instances, in turn, name the constant.
                let mut shells = vec![(shell, prop.to_string())];
                while let Some((shell, prop)) = shells.pop() {
                    for (orel, otext) in &code {
                        for inst in element(otext, &shell) {
                            let v = binding(block_from(otext, inst), &prop).unwrap_or_else(|| panic!("{orel}: a {shell} with no {prop}"));
                            if let Some(name) = v.strip_prefix("GlassIds.") {
                                named.push(name.to_string());
                            } else if let Some(outer) = v.strip_prefix("root.") {
                                let decl = otext[..inst].rfind("export component ").unwrap_or_else(|| panic!("{orel}: a {shell} handed `{v}` lies in a component"));
                                let holder = otext[decl + "export component ".len()..].split_whitespace().next().expect("its name").to_string();
                                shells.push((holder, outer.to_string()));
                            } else {
                                panic!("{orel}: a {shell}'s {prop} is a GlassIds constant or its holder's input: {v}");
                            }
                        }
                    }
                }
            } else {
                panic!("{rel}: a GlassSpot's id is a GlassIds constant or its shell's input: {id}");
            }
        }
    }
    named.sort();
    let mut want: Vec<String> =
        GlassId::ALL.iter().map(|id| id.name()).chain(glass_registry::SceneHost::ALL.iter().map(|h| h.name())).map(str::to_string).collect();
    want.sort();
    assert_eq!(named, want, "each constant named by one spot, and no other");
    let decl = block(&ui, "export global GlassIds");
    let mut constants: Vec<String> =
        name_at(decl, "out property <int>").map(|i| decl[i + "out property <int>".len()..].split(':').next().unwrap_or("").trim().to_string()).collect();
    constants.sort();
    assert_eq!(constants, want, "the constants are the ids Rust knows");
}

// ── The scene the table gives ───────────────────────────────────────────────────────────────────────────────────────

fn materials() -> glass_backdrop::Materials {
    glass_trial::materials_for(&TrialValues::default(), 1.0, falcon_gpu::glass::GLASS_TINT)
}

/// The hosts of step 1.2 that the window still has (its "every host" scenes).
const STEP_1_2: [GlassId; 6] = [GlassId::Speed, GlassId::PhotoMenu, GlassId::TileMenu, GlassId::LanguageList, GlassId::SortMenu, GlassId::Tip];

/// The window's state for each scene: step 1.2's three kinds of host with their neighbours in paint order (Settings and
/// its section list before the speed popup, the Review panel, its jump list, the toast and the notifications after it;
/// the floating EXIF panels before the menus, and the hover preview, which hides while a menu is open (`popup-open`); the
/// meter's tooltip between the menus and the tooltip), and step 1.3's direct surfaces (A/B Compare's pieces, with the
/// pointer on them, beside the info panel, the right pill and the "i" stub; the info panel's views, with its patches and
/// its armed row's light; the colour space's two notes; Settings, its section list's stale latch, the toast, the
/// notifications, the hover preview with its hole, the meter's tooltip, under the Mac's separate title bar), and step
/// 1.3's dialogs (each alone, the confirm dialog's copy sheet with its switch card, the font picker and the delete-preset
/// confirmation over the export sheet, the forget-display confirmation over Settings, About between the meter's tooltip
/// and the tooltip, the confirm dialog over the notifications and moved, under the Mac's separate title bar), in either
/// look, opened, moved and closed again.
fn set_up(app: &ui::MainWindow, name: &str) {
    let menus = [GlassId::PhotoMenu, GlassId::TileMenu, GlassId::LanguageList, GlassId::SortMenu];
    let sections = |app: &ui::MainWindow| {
        app.set_settings_open(true);
        app.set_dbg_jumplist(true);
    };
    let review = |app: &ui::MainWindow| {
        app.set_sel_open(true);
        crate::review_rows_tests::show_whole_list(app, review_rows(300));
        frame(app);
        let picks = crate::support::jump_rows(300, app.get_review_jump_n().max(0) as usize);
        app.set_review_jump_rows(slint::ModelRc::new(slint::VecModel::from(picks.iter().map(|&r| r as i32).collect::<Vec<i32>>())));
        crate::review_rows_tests::show_jump_entries(app);
        app.set_dbg_jumplist(true);
    };
    // The Review panel with its hover preview, as `glass_wire_tests` opens it.
    let preview = |app: &ui::MainWindow| {
        let (w, h) = crate::support::hover_card(1400.0, 900.0, 1.5, 1.0).card;
        app.set_hover_to_preview(true);
        app.set_sel_open(true);
        crate::review_rows_tests::show_whole_list(app, review_rows(20));
        app.set_sel_hover_cy(400.0);
        app.set_sel_preview_w(w);
        app.set_sel_preview_h(h);
        app.set_sel_preview_shown(true);
    };
    // The Review panel with a short list, its hover preview not shown.
    let review_short = |app: &ui::MainWindow| {
        app.set_hover_to_preview(true);
        app.set_sel_open(true);
        crate::review_rows_tests::show_whole_list(app, review_rows(20));
    };
    let meter = |app: &ui::MainWindow| {
        app.set_cache_meter_tip("Cache: behind 4/9, ahead 12/20".into());
        app.set_cache_meter_cx(300.0);
        app.set_cache_meter_cy(47.0);
        app.set_cache_meter_hover(true);
    };
    let toast = |app: &ui::MainWindow| {
        app.set_toast_text("Flagged — IMG_1017.JPG".into());
        app.set_toast_show(true);
    };
    match name {
        "nothing" => {}
        "speed" => open(app, GlassId::Speed, 0.0),
        "speed, big panels off" => {
            app.set_glass_under(0);
            open(app, GlassId::Speed, 0.0);
        }
        "speed between Settings and Review" => {
            sections(app);
            open(app, GlassId::Speed, 0.0);
            review(app);
        }
        "speed with the toast and the notifications" => {
            open(app, GlassId::Speed, 0.0);
            toast(app);
            app.set_notif_open(true);
        }
        "photo menu" | "tile menu" | "language list" | "sort menu" => {
            let k = ["photo menu", "tile menu", "language list", "sort menu"].iter().position(|n| *n == name).expect("a menu");
            open(app, menus[k], 300.0);
        }
        "every menu, moved" => {
            for id in menus {
                open(app, id, 760.0);
            }
        }
        "every menu after the Review panel and the floating panels, before the meter's tooltip" => {
            panels(app, &[(100.0, 120.0), (600.0, 200.0)]);
            review_short(app);
            for id in menus {
                open(app, id, 300.0);
            }
            meter(app);
        }
        "every menu opened over the hover preview, which a menu hides" => {
            preview(app);
            for id in menus {
                open(app, id, 300.0);
            }
        }
        "the hover preview and the tooltip" => {
            preview(app);
            open(app, GlassId::Tip, 300.0);
        }
        "tooltip" => open(app, GlassId::Tip, 300.0),
        "tooltip, moved and re-labelled" => open(app, GlassId::Tip, 900.0),
        "tooltip after the meter's" => {
            meter(app);
            open(app, GlassId::Tip, 500.0);
        }
        "tooltip under the Mac's separate title bar" => {
            app.set_mac_experiment_host(true);
            open(app, GlassId::Tip, 300.0);
        }
        "every host" => {
            for id in STEP_1_2 {
                open(app, id, 300.0);
            }
        }
        "every host with Settings, the toast and the meter's tooltip" => {
            sections(app);
            for id in STEP_1_2 {
                open(app, id, 300.0);
            }
            toast(app);
            meter(app);
        }
        "every host, closed again" => {
            for id in STEP_1_2 {
                open(app, id, 300.0);
            }
            frame(app);
            for id in STEP_1_2 {
                close(app, id);
            }
        }
        "every host with legacy blur" => {
            for id in STEP_1_2 {
                open(app, id, 300.0);
            }
            app.set_glass_on(false);
        }
        // Step 1.3, job A: the direct surfaces with their neighbours.
        "compare" => open(app, GlassId::CompareA, 300.0),
        "compare, the pointer on the A label and then on the bar" => {
            open(app, GlassId::CompareA, 300.0);
            frame(app);
            let a = crate::test_rig::mid(drawn(app, GlassId::CompareA));
            crate::test_rig::hover(app, a.0, a.1);
            wait(400);
            let bar = drawn(app, GlassId::CompareBar);
            crate::test_rig::hover(app, bar.0 + 3.0, bar.1 + bar.3 / 2.0);
            wait(60);
        }
        "compare with its info panel" => {
            open(app, GlassId::CompareA, 300.0);
            app.set_glass_pills(true);
            crate::glass_wire_tests::open_info(app, 1, 8);
        }
        "compare with the right pill" => open(app, GlassId::RightPill, 300.0),
        "compare with the right pill pinned" => open(app, GlassId::RightPill, 520.0),
        "compare in today's layout with the stub" => {
            open(app, GlassId::CompareA, 300.0);
            app.set_glass_pills(false);
            crate::glass_wire_tests::open_info(app, 1, 8);
            app.set_info_min(true);
        }
        "the info panel's full view" => open(app, GlassId::Info, 300.0),
        "the info panel's standard view, not on the real backdrop" => open(app, GlassId::Info, 520.0),
        "the info panel's full view with a selection armed" => {
            app.set_count_selected(3);
            open(app, GlassId::Info, 300.0);
        }
        "the info panel's full view and the stage's note" => {
            open(app, GlassId::Info, 300.0);
            open(app, GlassId::NoteStage, 300.0);
        }
        "the stage's note" => open(app, GlassId::NoteStage, 300.0),
        "the stage's note, re-worded" => open(app, GlassId::NoteStage, 520.0),
        "the full-screen line's note" => open(app, GlassId::NoteFs, 300.0),
        "the stage's note under the Mac's separate title bar" => {
            app.set_mac_experiment_host(true);
            open(app, GlassId::NoteStage, 300.0);
        }
        "Settings" => open(app, GlassId::Settings, 300.0),
        "Settings closed with its section list's latch still open" => {
            open(app, GlassId::Sections, 300.0);
            frame(app);
            app.set_settings_open(false);
        }
        "the toast" => open(app, GlassId::Toast, 300.0),
        "the notifications" => open(app, GlassId::Events, 300.0),
        "the hover preview" => open(app, GlassId::Preview, 300.0),
        "the meter's tooltip" => open(app, GlassId::MeterTip, 300.0),
        "the meter's tooltip under the Mac's separate title bar" => {
            app.set_mac_experiment_host(true);
            open(app, GlassId::MeterTip, 300.0);
        }
        "every direct surface" | "every direct surface with the big panels' look off" | "every direct surface with legacy blur" | "every direct surface, closed again" => {
            let direct = [GlassId::CompareA, GlassId::RightPill, GlassId::Settings, GlassId::Sections, GlassId::Toast, GlassId::Events, GlassId::MeterTip];
            for id in direct {
                open(app, id, 300.0);
            }
            match name {
                "every direct surface with the big panels' look off" => app.set_glass_under(0),
                "every direct surface with legacy blur" => app.set_glass_on(false),
                "every direct surface, closed again" => {
                    frame(app);
                    for id in direct {
                        close(app, id);
                    }
                }
                _ => {}
            }
        }
        // Step 1.3, job B: the dialogs, alone, over the panels they are opened from, under the meter's tooltip and the
        // tooltip, beside the floating panels, moved, in the other looks and closed again.
        "the confirmation" => open(app, GlassId::Confirm, 300.0),
        "the copy confirmation with rejects (its switch card)" => {
            app.set_out_reject_count(3);
            open(app, GlassId::Confirm, 300.0);
        }
        "the rotations reminder" => open(app, GlassId::RotReminder, 300.0),
        "the export sheet" => open(app, GlassId::Export, 300.0),
        "the export editor and its font picker"
        | "the export editor and its font picker with the dialogs' look off"
        | "the export editor and its font picker with legacy blur"
        | "the export editor and its font picker, closed again" => {
            app.set_export_mode(1);
            open(app, GlassId::Export, 300.0);
            open(app, GlassId::FontPicker, 300.0);
            match name {
                "the export editor and its font picker with the dialogs' look off" => app.set_glass_under(0),
                "the export editor and its font picker with legacy blur" => app.set_glass_on(false),
                "the export editor and its font picker, closed again" => {
                    frame(app);
                    close(app, GlassId::FontPicker);
                    close(app, GlassId::Export);
                }
                _ => {}
            }
        }
        "the export sheet and its delete-preset confirmation" => {
            open(app, GlassId::Export, 300.0);
            open(app, GlassId::PresetDel, 300.0);
        }
        "the welcome panel" => open(app, GlassId::Welcome, 300.0),
        "the open-with prompt" => open(app, GlassId::AssocPrompt, 300.0),
        "the update prompt" => open(app, GlassId::UpdatePrompt, 300.0),
        "Settings and its forget-display confirmation" => {
            open(app, GlassId::Settings, 300.0);
            open(app, GlassId::DisplayDel, 300.0);
        }
        "About" => open(app, GlassId::About, 300.0),
        "the meter's tooltip, About and the tooltip" => {
            meter(app);
            open(app, GlassId::About, 300.0);
            open(app, GlassId::Tip, 500.0);
        }
        "the confirmation over the notifications (two floating panels open hide under a dialog)" => {
            panels(app, &[(100.0, 120.0), (600.0, 200.0)]);
            app.set_notif_open(true);
            open(app, GlassId::Confirm, 300.0);
        }
        "the export editor's font picker (two floating panels open hide under a dialog)" => {
            panels(app, &[(100.0, 120.0), (600.0, 200.0)]);
            app.set_export_mode(1);
            open(app, GlassId::Export, 300.0);
            open(app, GlassId::FontPicker, 300.0);
        }
        "the confirmation, moved (fullscreen)" => {
            open(app, GlassId::Confirm, 300.0);
            frame(app);
            app.set_immersive(true);
        }
        "the confirmation under the Mac's separate title bar" => {
            app.set_mac_experiment_host(true);
            open(app, GlassId::Confirm, 300.0);
        }
        // Step 1.3, job C: the shells and the numbered hosts.
        "compare in today's layout with the stub, the pointer on it" => {
            open(app, GlassId::InfoStub, 300.0);
            frame(app);
            let at = crate::test_rig::mid(drawn(app, GlassId::InfoStub));
            crate::test_rig::hover(app, at.0, at.1);
            wait(400);
        }
        "the Review panel" => open(app, GlassId::Review, 300.0),
        "the Review panel with its jump list" => open(app, GlassId::Jump, 300.0),
        "the Review panel's jump list with an entry held" => open(app, GlassId::Jump, 520.0),
        "the Review panel with the big panels' look off" => {
            open(app, GlassId::Jump, 300.0);
            app.set_glass_under(0);
        }
        "the Review panel in fullscreen" => {
            open(app, GlassId::Jump, 300.0);
            app.set_immersive(true);
        }
        "the Review panel closed with its jump list's latch still open" => {
            open(app, GlassId::Jump, 300.0);
            frame(app);
            app.set_sel_open(false);
        }
        "four floating panels" => open(app, GlassId::FloatExif3, 600.0),
        "a floating panel closed below two others" => {
            let list = panels(app, &float_places(600.0)[..3]);
            frame(app);
            list.remove(0);
        }
        "a floating panel under the pointer" => {
            open(app, GlassId::FloatExif0, 600.0);
            frame(app);
            let at = crate::test_rig::mid(drawn(app, GlassId::FloatExif0));
            crate::test_rig::hover(app, at.0, at.1);
            wait(400);
        }
        "floating panels with legacy blur" => {
            open(app, GlassId::FloatExif1, 600.0);
            app.set_glass_on(false);
        }
        "the Review panel, its jump list and two floating panels" => {
            open(app, GlassId::Jump, 300.0);
            open(app, GlassId::FloatExif1, 900.0);
        }
        _ => panic!("no scene named {name}"),
    }
    flush();
}

const SCENES: [&str; 77] = [
    "nothing",
    "speed",
    "speed, big panels off",
    "speed between Settings and Review",
    "speed with the toast and the notifications",
    "photo menu",
    "tile menu",
    "language list",
    "sort menu",
    "every menu, moved",
    "every menu after the Review panel and the floating panels, before the meter's tooltip",
    "every menu opened over the hover preview, which a menu hides",
    "the hover preview and the tooltip",
    "tooltip",
    "tooltip, moved and re-labelled",
    "tooltip after the meter's",
    "tooltip under the Mac's separate title bar",
    "every host",
    "every host with Settings, the toast and the meter's tooltip",
    "every host, closed again",
    "every host with legacy blur",
    "compare",
    "compare, the pointer on the A label and then on the bar",
    "compare with its info panel",
    "compare with the right pill",
    "compare with the right pill pinned",
    "compare in today's layout with the stub",
    "the info panel's full view",
    "the info panel's standard view, not on the real backdrop",
    "the info panel's full view with a selection armed",
    "the info panel's full view and the stage's note",
    "the stage's note",
    "the stage's note, re-worded",
    "the full-screen line's note",
    "the stage's note under the Mac's separate title bar",
    "Settings",
    "Settings closed with its section list's latch still open",
    "the toast",
    "the notifications",
    "the hover preview",
    "the meter's tooltip",
    "the meter's tooltip under the Mac's separate title bar",
    "every direct surface",
    "every direct surface with the big panels' look off",
    "every direct surface with legacy blur",
    "every direct surface, closed again",
    "the confirmation",
    "the copy confirmation with rejects (its switch card)",
    "the rotations reminder",
    "the export sheet",
    "the export editor and its font picker",
    "the export sheet and its delete-preset confirmation",
    "the welcome panel",
    "the open-with prompt",
    "the update prompt",
    "Settings and its forget-display confirmation",
    "About",
    "the meter's tooltip, About and the tooltip",
    "the confirmation over the notifications (two floating panels open hide under a dialog)",
    "the export editor's font picker (two floating panels open hide under a dialog)",
    "the confirmation, moved (fullscreen)",
    "the confirmation under the Mac's separate title bar",
    "the export editor and its font picker with the dialogs' look off",
    "the export editor and its font picker with legacy blur",
    "the export editor and its font picker, closed again",
    "compare in today's layout with the stub, the pointer on it",
    "the Review panel",
    "the Review panel with its jump list",
    "the Review panel's jump list with an entry held",
    "the Review panel with the big panels' look off",
    "the Review panel in fullscreen",
    "the Review panel closed with its jump list's latch still open",
    "four floating panels",
    "a floating panel closed below two others",
    "a floating panel under the pointer",
    "floating panels with legacy blur",
    "the Review panel, its jump list and two floating panels",
];

/// One surface of a recorded scene: a host on the registry, as the table gives it (its rectangle, corner and hover, and
/// what it carries: a patch, a light, a hole). Every surface of the scene is one (step 1.3 (d): every host is a row), so
/// each is compared whole.
struct Want(DSurface);

trait Recorded {
    fn at(self, rect: [f32; 4], radius: f32, hover: f32) -> Want;
}

impl Recorded for Surface {
    fn at(self, rect: [f32; 4], radius: f32, hover: f32) -> Want {
        Want(DSurface { surf: self, rect, radius, hover, backing: None, hole: None, light: None })
    }
}

impl Want {
    fn with(mut self, f: impl FnOnce(&mut DSurface)) -> Want {
        f(&mut self.0);
        self
    }
    /// The darker patch under two buttons.
    fn backing(self, rects: [[f32; 4]; 2], radius: f32, level: [f32; 2]) -> Want {
        self.with(|d| d.backing = Some(glass_backdrop::Backing { rects, radius, level }))
    }
    /// The light under the armed row.
    fn light(self, r: [f32; 4], radius: f32, sigma: f32, strength: f32) -> Want {
        self.with(|d| d.light = Some(falcon_gpu::glass::GlassLight { x: r[0], y: r[1], w: r[2], h: r[3], radius, sigma, strength }))
    }
    /// The part drawn without glass.
    fn hole(self, r: [f32; 4]) -> Want {
        self.with(|d| d.hole = Some(r))
    }
}

/// THE RECORDED SCENES: (scene, the frost asked for with no tile planned, and with every tile planned, the surfaces in
/// paint order, the tiles planned). Recorded while the old wiring still stood beside the registry and equalled it: step
/// 1.2's phase A (23 November 2026; its two scenes of the hover preview added after it) and step 1.3's (job A, the same
/// day: all 47 scenes, with every host it moved at its exact place, corner, hover and what it carries; the scene and the
/// slot writes of both ways equal element for element, but for "the info panel's full view and the stage's note", where
/// the old scene listed the stage's note after the panel and the table lists it where the window paints it, before); job
/// B's (the same day: all 66 scenes, the scene, the tiles, the frost list, the big panels' blocks, every slot and every
/// `BigGlass` flag of both ways equal element for element, and each open dialog's report its old rectangle, but for "the
/// meter's tooltip, About and the tooltip", where the old scene listed About first and the table lists it where the
/// window paints it, after the meter's tooltip); and job C's (the same day: all 59 scenes, with the "i" stub, the Review
/// panel, its jump list and the floating EXIF panels at their exact places and hovers, and the slot writes and the Review
/// panel's flag of both ways equal everywhere). The two jobs' scenes are recorded once each, joined in step 1.3 (d).
/// Geometry measured with bundled Inter. The browse-speed panel with its explanations in hover texts is 253 px high.
#[rustfmt::skip]
fn recorded() -> Vec<(&'static str, bool, bool, Vec<Want>, usize)> {
    use Surface as S;
    vec![
        ("nothing", false, false, vec![], 0),
        ("speed", false, false, vec![S::Speed.at([44.0, 47.0, 440.0, 253.0], 12.0, 1.0)], 1),
        ("speed, big panels off", false, false, vec![], 0),
        ("speed between Settings and Review", false, false, vec![S::Settings.at([3.0, 47.0, 360.0, 850.0], 12.0, 1.0), S::Sections.at([371.0, 111.0, 147.0, 339.0], 12.0, 1.0), S::Speed.at([44.0, 47.0, 440.0, 253.0], 12.0, 1.0), S::Review.at([3.0, 47.0, 500.0, 850.0], 12.0, 1.0), S::Jump.at([511.0, 206.0, 93.882355, 542.0], 12.0, 1.0)], 5),
        ("speed with the toast and the notifications", false, false, vec![S::Speed.at([44.0, 47.0, 440.0, 253.0], 12.0, 1.0), S::Toast.at([1077.0, 47.0, 320.0, 68.0], 12.0, 0.0), S::Events.at([1037.0, 47.0, 360.0, 440.0], 12.0, 1.0)], 3),
        ("photo menu", true, false, vec![S::PhotoMenu.at([300.0, 110.0, 224.0, 782.0], 12.0, 0.0)], 1),
        ("tile menu", true, false, vec![S::TileMenu.at([300.0, 200.0, 224.0, 690.0], 12.0, 0.0)], 1),
        ("language list", true, false, vec![S::LanguageList.at([300.0, 240.0, 220.0, 114.0], 12.0, 0.0)], 1),
        ("sort menu", true, false, vec![S::SortMenu.at([300.0, 47.0, 190.0, 298.0], 12.0, 0.0)], 1),
        ("every menu, moved", true, false, vec![S::PhotoMenu.at([760.0, 110.0, 224.0, 782.0], 12.0, 0.0), S::TileMenu.at([760.0, 200.0, 224.0, 690.0], 12.0, 0.0), S::LanguageList.at([760.0, 240.0, 220.0, 114.0], 12.0, 0.0), S::SortMenu.at([760.0, 47.0, 190.0, 298.0], 12.0, 0.0)], 4),
        ("every menu after the Review panel and the floating panels, before the meter's tooltip", true, false, vec![S::Review.at([3.0, 47.0, 500.0, 850.0], 12.0, 1.0), S::FloatExif(0).at([100.0, 120.0, 308.0, 164.0], 12.0, 0.0), S::FloatExif(1).at([600.0, 200.0, 308.0, 164.0], 12.0, 0.0), S::PhotoMenu.at([300.0, 110.0, 224.0, 782.0], 12.0, 0.0), S::TileMenu.at([300.0, 200.0, 224.0, 690.0], 12.0, 0.0), S::LanguageList.at([300.0, 240.0, 220.0, 114.0], 12.0, 0.0), S::SortMenu.at([300.0, 47.0, 190.0, 298.0], 12.0, 0.0), S::MeterTip.at([208.5, 47.0, 183.0, 22.0], 6.0, 0.0)], 8),
        ("every menu opened over the hover preview, which a menu hides", true, false, vec![S::Review.at([3.0, 47.0, 500.0, 850.0], 12.0, 1.0), S::PhotoMenu.at([300.0, 110.0, 224.0, 782.0], 12.0, 0.0), S::TileMenu.at([300.0, 200.0, 224.0, 690.0], 12.0, 0.0), S::LanguageList.at([300.0, 240.0, 220.0, 114.0], 12.0, 0.0), S::SortMenu.at([300.0, 47.0, 190.0, 298.0], 12.0, 0.0)], 5),
        ("the hover preview and the tooltip", false, false, vec![S::Review.at([3.0, 47.0, 500.0, 850.0], 12.0, 1.0), S::Preview.at([511.0, 167.0, 693.0, 466.0], 6.0, 1.0).hole([517.0, 173.0, 681.0, 454.0]), S::Tip.at([255.0, 47.0, 90.0, 22.0], 6.0, 0.0)], 3),
        ("tooltip", false, false, vec![S::Tip.at([255.0, 47.0, 90.0, 22.0], 6.0, 0.0)], 1),
        ("tooltip, moved and re-labelled", false, false, vec![S::Tip.at([805.0, 47.0, 190.0, 22.0], 6.0, 0.0)], 1),
        ("tooltip after the meter's", false, false, vec![S::MeterTip.at([208.5, 47.0, 183.0, 22.0], 6.0, 0.0), S::Tip.at([455.0, 47.0, 90.0, 22.0], 6.0, 0.0)], 2),
        ("tooltip under the Mac's separate title bar", false, false, vec![], 0),
        ("every host", true, false, vec![S::Speed.at([44.0, 47.0, 440.0, 253.0], 12.0, 1.0), S::PhotoMenu.at([300.0, 110.0, 224.0, 782.0], 12.0, 0.0), S::TileMenu.at([300.0, 200.0, 224.0, 690.0], 12.0, 0.0), S::LanguageList.at([300.0, 240.0, 220.0, 114.0], 12.0, 0.0), S::SortMenu.at([300.0, 47.0, 190.0, 298.0], 12.0, 0.0), S::Tip.at([255.0, 47.0, 90.0, 22.0], 6.0, 0.0)], 6),
        ("every host with Settings, the toast and the meter's tooltip", true, false, vec![S::Settings.at([3.0, 47.0, 360.0, 850.0], 12.0, 1.0), S::Sections.at([371.0, 111.0, 147.0, 339.0], 12.0, 1.0), S::Speed.at([44.0, 47.0, 440.0, 253.0], 12.0, 1.0), S::Toast.at([1077.0, 47.0, 320.0, 68.0], 12.0, 0.0), S::PhotoMenu.at([300.0, 110.0, 224.0, 782.0], 12.0, 0.0), S::TileMenu.at([300.0, 200.0, 224.0, 690.0], 12.0, 0.0), S::LanguageList.at([300.0, 240.0, 220.0, 114.0], 12.0, 0.0), S::SortMenu.at([300.0, 47.0, 190.0, 298.0], 12.0, 0.0), S::MeterTip.at([208.5, 47.0, 183.0, 22.0], 6.0, 0.0), S::Tip.at([255.0, 47.0, 90.0, 22.0], 6.0, 0.0)], 10),
        ("every host, closed again", false, false, vec![], 0),
        ("every host with legacy blur", false, false, vec![], 0),
        ("compare", true, false, vec![S::CompareA.at([336.5, 52.0, 128.0, 34.0], 12.0, 0.0), S::CompareB.at([935.5, 52.0, 129.0, 34.0], 12.0, 0.0), S::CompareBar.at([475.0, 52.0, 451.0, 34.0], 12.0, 0.0).backing([[479.0, 56.0, 116.0, 26.0], [603.0, 56.0, 53.0, 26.0]], 8.0, [0.3, 0.3])], 3),
        ("compare, the pointer on the A label and then on the bar", true, false, vec![S::CompareA.at([336.5, 52.0, 128.0, 34.0], 12.0, 0.4861486), S::CompareB.at([935.5, 52.0, 129.0, 34.0], 12.0, 0.0), S::CompareBar.at([475.0, 52.0, 451.0, 34.0], 12.0, 0.8056576).backing([[479.0, 56.0, 116.0, 26.0], [603.0, 56.0, 53.0, 26.0]], 8.0, [0.3, 0.3])], 3),
        ("compare with its info panel", true, false, vec![S::CompareA.at([336.5, 52.0, 128.0, 34.0], 12.0, 0.0), S::CompareB.at([935.5, 52.0, 129.0, 34.0], 12.0, 0.0), S::CompareBar.at([475.0, 52.0, 451.0, 34.0], 12.0, 0.0).backing([[479.0, 56.0, 116.0, 26.0], [603.0, 56.0, 53.0, 26.0]], 8.0, [0.3, 0.3]), S::Info.at([1059.0, 537.0, 323.0, 243.0], 12.0, 0.0).backing([[1075.0, 738.0, 70.0, 26.0], [1149.0, 738.0, 86.0, 26.0]], 6.0, [0.18, 0.1])], 4),
        ("compare with the right pill", true, false, vec![S::CompareA.at([409.5, 52.0, 55.0, 34.0], 12.0, 0.0), S::CompareB.at([935.5, 52.0, 54.0, 34.0], 12.0, 0.0), S::CompareBar.at([475.0, 52.0, 451.0, 34.0], 12.0, 0.0).backing([[479.0, 56.0, 116.0, 26.0], [603.0, 56.0, 53.0, 26.0]], 8.0, [0.3, 0.3]), S::RightPill.at([1154.0, 746.0, 228.0, 34.0], 12.0, 0.0)], 4),
        ("compare with the right pill pinned", true, false, vec![S::CompareA.at([409.5, 52.0, 55.0, 34.0], 12.0, 0.0), S::CompareB.at([935.5, 52.0, 54.0, 34.0], 12.0, 0.0), S::CompareBar.at([475.0, 52.0, 451.0, 34.0], 12.0, 0.0).backing([[479.0, 56.0, 116.0, 26.0], [603.0, 56.0, 53.0, 26.0]], 8.0, [0.3, 0.3]), S::RightPill.at([1044.0, 746.0, 338.0, 34.0], 12.0, 0.0)], 4),
        ("compare in today's layout with the stub", true, false, vec![S::CompareA.at([336.5, 52.0, 128.0, 34.0], 12.0, 0.0), S::CompareB.at([935.5, 52.0, 129.0, 34.0], 12.0, 0.0), S::CompareBar.at([475.0, 52.0, 451.0, 34.0], 12.0, 0.0).backing([[479.0, 56.0, 116.0, 26.0], [603.0, 56.0, 53.0, 26.0]], 8.0, [0.3, 0.3]), S::InfoStub.at([1342.0, 740.0, 40.0, 40.0], 12.0, 0.0)], 4),
        ("the info panel's full view", false, false, vec![S::InfoFull.at([1059.0, 391.0, 323.0, 389.0], 12.0, 1.0).backing([[1075.0, 738.0, 70.0, 26.0], [1149.0, 738.0, 86.0, 26.0]], 6.0, [0.18, 0.1])], 1),
        ("the info panel's standard view, not on the real backdrop", false, false, vec![], 0),
        ("the info panel's full view with a selection armed", false, false, vec![S::InfoFull.at([1035.0, 391.0, 347.0, 389.0], 12.0, 1.0).light([1042.0, 732.0, 325.0, 38.0], 12.0, 4.0, 0.82)], 1),
        ("the info panel's full view and the stage's note", false, false, vec![S::Note.at([18.0, 712.0, 232.0, 28.0], 6.0, 0.0), S::InfoFull.at([1059.0, 391.0, 323.0, 389.0], 12.0, 1.0).backing([[1075.0, 738.0, 70.0, 26.0], [1149.0, 738.0, 86.0, 26.0]], 6.0, [0.18, 0.1])], 2),
        ("the stage's note", false, false, vec![S::Note.at([18.0, 712.0, 232.0, 28.0], 6.0, 0.0)], 1),
        ("the stage's note, re-worded", false, false, vec![S::Note.at([18.0, 699.0, 232.0, 41.0], 6.0, 0.0)], 1),
        ("the full-screen line's note", false, false, vec![S::Note.at([22.0, 823.0, 232.0, 28.0], 6.0, 0.0)], 1),
        ("the stage's note under the Mac's separate title bar", false, false, vec![], 0),
        ("Settings", false, false, vec![S::Settings.at([3.0, 47.0, 360.0, 850.0], 12.0, 1.0)], 1),
        ("Settings closed with its section list's latch still open", false, false, vec![], 0),
        ("the toast", false, false, vec![S::Toast.at([1077.0, 47.0, 320.0, 68.0], 12.0, 0.0)], 1),
        ("the notifications", false, false, vec![S::Events.at([1037.0, 47.0, 360.0, 440.0], 12.0, 1.0)], 1),
        ("the hover preview", false, false, vec![S::Review.at([3.0, 47.0, 500.0, 850.0], 12.0, 1.0), S::Preview.at([511.0, 167.0, 693.0, 466.0], 6.0, 1.0).hole([517.0, 173.0, 681.0, 454.0])], 2),
        ("the meter's tooltip", false, false, vec![S::MeterTip.at([208.5, 47.0, 183.0, 22.0], 6.0, 0.0)], 1),
        ("the meter's tooltip under the Mac's separate title bar", false, false, vec![], 0),
        ("every direct surface", true, false, vec![S::CompareA.at([336.5, 52.0, 128.0, 34.0], 12.0, 0.0), S::CompareB.at([935.5, 52.0, 129.0, 34.0], 12.0, 0.0), S::CompareBar.at([475.0, 52.0, 451.0, 34.0], 12.0, 0.0).backing([[479.0, 56.0, 116.0, 26.0], [603.0, 56.0, 53.0, 26.0]], 8.0, [0.3, 0.3]), S::RightPill.at([1154.0, 746.0, 228.0, 34.0], 12.0, 0.0), S::Settings.at([3.0, 47.0, 360.0, 850.0], 12.0, 1.0), S::Sections.at([371.0, 111.0, 147.0, 339.0], 12.0, 1.0), S::Toast.at([1077.0, 47.0, 320.0, 68.0], 12.0, 0.0), S::Events.at([1037.0, 47.0, 360.0, 440.0], 12.0, 1.0), S::MeterTip.at([208.5, 47.0, 183.0, 22.0], 6.0, 0.0)], 9),
        ("every direct surface with the big panels' look off", true, false, vec![S::CompareA.at([336.5, 52.0, 128.0, 34.0], 12.0, 0.0), S::CompareB.at([935.5, 52.0, 129.0, 34.0], 12.0, 0.0), S::CompareBar.at([475.0, 52.0, 451.0, 34.0], 12.0, 0.0).backing([[479.0, 56.0, 116.0, 26.0], [603.0, 56.0, 53.0, 26.0]], 8.0, [0.3, 0.3]), S::RightPill.at([1154.0, 746.0, 228.0, 34.0], 12.0, 0.0), S::Toast.at([1077.0, 47.0, 320.0, 68.0], 12.0, 0.0), S::MeterTip.at([208.5, 47.0, 183.0, 22.0], 6.0, 0.0)], 6),
        ("every direct surface with legacy blur", false, false, vec![], 0),
        ("every direct surface, closed again", false, false, vec![], 0),
        ("the confirmation", false, false, vec![S::Confirm.at([504.0, 385.0, 392.0, 175.0], 12.0, 1.0)], 1),
        ("the copy confirmation with rejects (its switch card)", false, false, vec![S::Confirm.at([504.0, 357.0, 392.0, 231.0], 12.0, 1.0)], 1),
        ("the rotations reminder", false, false, vec![S::RotReminder.at([504.0, 401.0, 392.0, 142.0], 12.0, 1.0)], 1),
        ("the export sheet", false, false, vec![S::Export.at([440.0, 334.5, 520.0, 275.0], 12.0, 1.0)], 1),
        ("the export editor and its font picker", false, false, vec![S::Export.at([340.0, 260.0, 720.0, 424.0], 12.0, 1.0), S::FontPicker.at([540.0, 252.0, 320.0, 440.0], 12.0, 1.0)], 2),
        ("the export sheet and its delete-preset confirmation", false, false, vec![S::Export.at([440.0, 334.5, 520.0, 275.0], 12.0, 1.0), S::PresetDel.at([504.0, 391.0, 392.0, 163.0], 12.0, 1.0)], 2),
        ("the welcome panel", false, false, vec![S::Welcome.at([186.0, 151.0, 1028.0, 642.0], 12.0, 1.0)], 1),
        ("the open-with prompt", false, false, vec![S::AssocPrompt.at([480.0, 361.0, 440.0, 222.0], 12.0, 1.0)], 1),
        ("the update prompt", false, false, vec![S::UpdatePrompt.at([480.0, 405.0, 440.0, 134.0], 12.0, 1.0)], 1),
        ("Settings and its forget-display confirmation", false, false, vec![S::Settings.at([3.0, 47.0, 360.0, 850.0], 12.0, 1.0), S::DisplayDel.at([504.0, 384.0, 392.0, 176.0], 12.0, 1.0)], 2),
        ("About", false, false, vec![S::About.at([480.0, 340.0, 440.0, 264.0], 12.0, 1.0)], 1),
        ("the meter's tooltip, About and the tooltip", false, false, vec![S::MeterTip.at([208.5, 47.0, 183.0, 22.0], 6.0, 0.0), S::About.at([480.0, 340.0, 440.0, 264.0], 12.0, 1.0), S::Tip.at([455.0, 47.0, 90.0, 22.0], 6.0, 0.0)], 3),
        ("the confirmation over the notifications (two floating panels open hide under a dialog)", false, false, vec![S::Events.at([1037.0, 47.0, 360.0, 440.0], 12.0, 1.0), S::Confirm.at([504.0, 385.0, 392.0, 175.0], 12.0, 1.0)], 2),
        ("the export editor's font picker (two floating panels open hide under a dialog)", false, false, vec![S::Export.at([340.0, 260.0, 720.0, 424.0], 12.0, 1.0), S::FontPicker.at([540.0, 252.0, 320.0, 440.0], 12.0, 1.0)], 2),
        ("the confirmation, moved (fullscreen)", false, false, vec![S::Confirm.at([504.0, 363.0, 392.0, 175.0], 12.0, 1.0)], 1),
        // 7 December 2026: the dialogs' look (`dlg-d`) is off under the Mac's separate title bar: today's sheet.
        ("the confirmation under the Mac's separate title bar", false, false, vec![], 0),
        ("the export editor and its font picker with the dialogs' look off", false, false, vec![], 0),
        ("the export editor and its font picker with legacy blur", false, false, vec![], 0),
        ("the export editor and its font picker, closed again", false, false, vec![], 0),
        ("compare in today's layout with the stub, the pointer on it", true, false, vec![S::CompareA.at([336.5, 52.0, 128.0, 34.0], 12.0, 0.0), S::CompareB.at([935.5, 52.0, 129.0, 34.0], 12.0, 0.0), S::CompareBar.at([475.0, 52.0, 451.0, 34.0], 12.0, 0.0).backing([[479.0, 56.0, 116.0, 26.0], [603.0, 56.0, 53.0, 26.0]], 8.0, [0.3, 0.3]), S::InfoStub.at([1342.0, 740.0, 40.0, 40.0], 12.0, 1.0)], 4),
        ("the Review panel", false, false, vec![S::Review.at([3.0, 47.0, 500.0, 850.0], 12.0, 1.0)], 1),
        ("the Review panel with its jump list", false, false, vec![S::Review.at([3.0, 47.0, 500.0, 850.0], 12.0, 1.0), S::Jump.at([511.0, 206.0, 93.882355, 542.0], 12.0, 1.0)], 2),
        ("the Review panel's jump list with an entry held", false, false, vec![S::Review.at([3.0, 47.0, 500.0, 850.0], 12.0, 1.0), S::Jump.at([511.0, 179.69412, 93.882355, 594.61176], 12.0, 1.0)], 2),
        ("the Review panel with the big panels' look off", false, false, vec![], 0),
        ("the Review panel in fullscreen", false, false, vec![], 0),
        ("the Review panel closed with its jump list's latch still open", false, false, vec![], 0),
        ("four floating panels", true, false, vec![S::FloatExif(0).at([400.0, 120.0, 308.0, 164.0], 12.0, 0.0), S::FloatExif(1).at([800.0, 160.0, 308.0, 164.0], 12.0, 0.0), S::FloatExif(2).at([400.0, 480.0, 308.0, 164.0], 12.0, 0.0), S::FloatExif(3).at([800.0, 520.0, 308.0, 164.0], 12.0, 0.0)], 4),
        ("a floating panel closed below two others", true, false, vec![S::FloatExif(0).at([800.0, 160.0, 308.0, 164.0], 12.0, 0.0), S::FloatExif(1).at([400.0, 480.0, 308.0, 164.0], 12.0, 0.0)], 2),
        ("a floating panel under the pointer", true, false, vec![S::FloatExif(0).at([400.0, 120.0, 308.0, 164.0], 12.0, 1.0)], 1),
        ("floating panels with legacy blur", false, false, vec![], 0),
        ("the Review panel, its jump list and two floating panels", true, false, vec![S::Review.at([3.0, 47.0, 500.0, 850.0], 12.0, 1.0), S::Jump.at([511.0, 206.0, 93.882355, 542.0], 12.0, 1.0), S::FloatExif(0).at([700.0, 120.0, 308.0, 164.0], 12.0, 0.0), S::FloatExif(1).at([1084.0, 160.0, 308.0, 164.0], 12.0, 0.0)], 4),
    ]
}

/// THE SCENE THE TABLE GIVES IS THE RECORDED ONE: in every state that matters of the hosts on the registry and their
/// neighbours in paint order, in both looks, opened, moved and closed again, the scene (`d_scene`: the table's walk) is the recorded one, element for element: the same surfaces in the same paint order,
/// each host on the registry at the same rectangle, corner and hover with what it carries and nothing more; the frost list says the same,
/// with no tile and with every tile planned; and each host's slot (`set_d_slots`) is the one its planned tile gives, off
/// for a host outside the scene. The original comparison used the old wiring beside the registry.
/// The same scenes now record the rectangles and backings with Inter.
///
/// FALSIFIER (run): take the tooltip's run before the meter's tooltip in `glass_trial::d_scene`: "tooltip after the meter's"
/// finds the tooltip first. Step 1.3 (runs): hold the info panel's Full view at its pushed hover
/// (`Hover::HeldOnSheet`): "the info panel's full view" at hover 0; mount the section list on its latch alone
/// (`secj-mounted` without `settings-open`): "Settings closed with its section list's latch still open" lists Sections.
/// Job B (run): the export sheet's row mounted always (`mounted: |_| true`): "the export editor and its font picker,
/// closed again" lists Export at its last rectangle.
/// Job C (run): mount the jump list's card on its latch alone (`jump-mounted` without `review-mounted`): "the Review panel
/// closed with its jump list's latch still open" lists Jump.
/// Step 1.3 (d) (run r1), every surface compared whole: the tooltip's row at the panels' corner (`Radius::Panel`): "the
/// hover preview and the tooltip: Tip as the table gives it" (radius 12 for 6).
#[test]
fn the_scene_the_table_gives_is_the_recorded_one() {
    let recorded = recorded();
    assert_eq!(recorded.iter().map(|r| r.0).collect::<Vec<_>>(), SCENES.to_vec(), "a record for every scene");
    for (name, frost_none, frost_all, want, n_tiles) in recorded {
        let app = glass_app();
        set_up(&app, name);
        frame(&app);
        let d = glass_trial::d_scene(&app);
        assert_eq!(d.iter().map(|s| s.surf).collect::<Vec<_>>(), want.iter().map(|w| w.0.surf).collect::<Vec<_>>(), "{name}: the surfaces in paint order");
        for (s, w) in d.iter().zip(&want) {
            assert_eq!(*s, w.0, "{name}: {:?} as the table gives it", w.0.surf);
        }
        let tiles = glass_backdrop::plan(&d, 1.0, &materials(), (4096, 4096)).unwrap_or_default();
        assert_eq!(tiles.len(), n_tiles, "{name}: the tiles planned");
        assert_eq!((glass_trial::d_legacy_frost(&d, &[]), glass_trial::d_legacy_frost(&d, &tiles)), (frost_none, frost_all), "{name}: the frost list");
        glass_trial::set_d_slots(&app, &tiles, &d);
        for row in &TABLE {
            let planned = d
                .iter()
                .find(|s| row.surface.has(s.surf))
                .and_then(|s| tiles.iter().find(|t| t.surf == s.surf).map(|t| glass_trial::d_slot_for(s.rect, t, 1.0)));
            assert_eq!(glass_registry::slot(&app, row.id), planned.unwrap_or_default(), "{name}: {:?}'s slot", row.id);
        }
    }
}
