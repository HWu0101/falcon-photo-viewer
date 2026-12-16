//! THE DIALOG STACK (the clean-up's step 1.4 (e), 23 November 2026): every modal layer of the main window in ONE table,
//! innermost first (the order a person's Escape peels them), and the facts the window reads from it.
//!
//! The window holds ONE list of the layers' open conditions (`layer-open` in `main_window.slint`, in the order of
//! `ModalLayerKey` in structs.slint) and reads it once: `layers: layer-facts(layer-open)`. [`facts`] answers that pure
//! callback from [`LAYERS`]: how many open layers dim the title bar, whether one of them is a real dialog, a blocking
//! one, one that takes every key or one that is modal without being a dialog, and which layer Escape and Enter answer.
//! The callback is pure, so Slint runs it inside the binding, in the same pass as the properties that read `layers`.
//!
//! [`wire`] sets the callback. It runs straight after `MainWindow::new()` wherever a window is made (the app's `main`,
//! the test rig's `bare`, the picture lanes' `rig`): setting a Slint callback's handler notifies no binding, so a binding
//! that had read `layers` before it would keep the empty answer until a layer opened or closed. (Every layer is closed
//! when the window is made, so the empty answer is the right one until then.)
//!
//! Compiled into `falcon-native` and, through `#[path]`, into `platform-tests/stage_look.rs`, so it uses only `falcon_ui`
//! and Slint.
//!
//! A NEW LAYER (a dialog): its host and its `dim-<K>` in `main_window.slint`; one term in `layer-open`, one member of
//! `ModalLayerKey` and one row here, each in the same place of the order; its arm in `layer-escape` (and in
//! `layer-enter` when it answers Enter); and in `dialog_stack_tests.rs` its opening (`open_one`), its `name` and its row
//! of `TRUTH`.

use falcon_ui as ui;
use slint::Model;
use ui::ModalLayerKey as K;

/// One modal layer and the lists of the window it is a member of.
#[derive(Clone, Copy, Debug)]
pub struct Layer {
    pub key: K,
    /// It dims the title bar while it is open (it has a `dim-<K>`): counted in `dlg-dims`.
    pub dims: bool,
    /// A real dialog: `real-dialog-open`, and through it `dialog-open`, `modal-open` and the browsing keys' gate.
    pub real: bool,
    /// It draws its scrim above the panels the title bar's buttons open: `modal-blocking` (and the toast's cover).
    pub blocking: bool,
    /// It answers Enter (its arm in `layer-enter`); in the Library, Enter stays with the window's arms
    /// (`library-key-stays`).
    pub enter_stays: bool,
    /// It takes every key (About: Escape closes it, every other key does nothing).
    pub swallows_keys: bool,
    /// Modal without being one of `dialog-open`'s (the welcome guide): a term of `modal-open`, `toast-blocked`,
    /// `browse-blocked`, `inspection-blocked`, and without the Mac's own window controls of `modal-open-fs`.
    pub modal_not_dialog: bool,
}

/// THE TABLE: one row per member of `ModalLayerKey`, in its order (checked below, when the app is compiled).
#[rustfmt::skip]
pub const LAYERS: [Layer; 13] = [
    Layer { key: K::About,     dims: true,  real: true,  blocking: true,  enter_stays: false, swallows_keys: true,  modal_not_dialog: false },
    Layer { key: K::Language,  dims: false, real: false, blocking: false, enter_stays: false, swallows_keys: false, modal_not_dialog: false },
    Layer { key: K::Ddel,      dims: true,  real: true,  blocking: true,  enter_stays: true,  swallows_keys: false, modal_not_dialog: false },
    Layer { key: K::Pdel,      dims: true,  real: false, blocking: false, enter_stays: true,  swallows_keys: false, modal_not_dialog: false },
    Layer { key: K::Font,      dims: true,  real: false, blocking: false, enter_stays: false, swallows_keys: false, modal_not_dialog: false },
    Layer { key: K::Upd,       dims: true,  real: true,  blocking: true,  enter_stays: false, swallows_keys: false, modal_not_dialog: false },
    Layer { key: K::Asc,       dims: true,  real: true,  blocking: true,  enter_stays: false, swallows_keys: false, modal_not_dialog: false },
    Layer { key: K::Wel,       dims: true,  real: false, blocking: false, enter_stays: false, swallows_keys: false, modal_not_dialog: true  },
    Layer { key: K::WmLarge,   dims: false, real: false, blocking: false, enter_stays: false, swallows_keys: false, modal_not_dialog: false },
    Layer { key: K::ExpEditor, dims: false, real: false, blocking: false, enter_stays: false, swallows_keys: false, modal_not_dialog: false },
    Layer { key: K::Exp,       dims: true,  real: true,  blocking: true,  enter_stays: false, swallows_keys: false, modal_not_dialog: false },
    Layer { key: K::Rot,       dims: true,  real: true,  blocking: true,  enter_stays: true,  swallows_keys: false, modal_not_dialog: false },
    Layer { key: K::Cf,        dims: true,  real: true,  blocking: true,  enter_stays: true,  swallows_keys: false, modal_not_dialog: false },
];

// The table's order is the enum's: row i holds the member whose place is i, so a row out of place, or a member left
// without a row anywhere before the last row, does not compile. (A member added after the last with no row: `wire`'s
// count check and the rows of `dialog_stack_tests.rs`.)
const _: () = {
    let mut i = 0;
    while i < LAYERS.len() {
        assert!(LAYERS[i].key as usize == i, "dialog_stack::LAYERS: a row out of ModalLayerKey's order (structs.slint)");
        i += 1;
    }
};

/// The facts of the open layers: `open` is `layer-open`, one flag per row of [`LAYERS`] in its order.
pub fn facts(open: impl IntoIterator<Item = bool>) -> ui::LayerFacts {
    let mut f = ui::LayerFacts::default();
    for (i, (layer, open)) in LAYERS.iter().zip(open).enumerate() {
        if !open {
            continue;
        }
        if f.top_plus_one == 0 {
            f.top_plus_one = i as i32 + 1;
            f.top = layer.key;
        }
        if layer.enter_stays && !f.enter_stays {
            f.enter_stays = true;
            f.enter_top = layer.key;
        }
        f.dims += i32::from(layer.dims);
        f.real |= layer.real;
        f.blocking |= layer.blocking;
        f.swallows_keys |= layer.swallows_keys;
        f.modal_not_dialog |= layer.modal_not_dialog;
    }
    f
}

/// Sets the window's `layer-facts` to [`facts`]: straight after `MainWindow::new()` (see the file's head).
pub fn wire(app: &ui::MainWindow) {
    app.on_layer_facts(|open| {
        debug_assert_eq!(open.row_count(), LAYERS.len(), "layer-open (main_window.slint) and dialog_stack::LAYERS: one term per row");
        facts(open.iter())
    });
}
