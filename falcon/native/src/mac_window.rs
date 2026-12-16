//! macOS only (mounted under `cfg(target_os = "macos")`): the window's native chrome and title bar, its full-screen
//! observers, the Metal layer's colour space, and the screen probes.
use super::*;

/// macOS (v0.9.14, ColorSync layer probe — DIAGNOSTIC, owner-approved; NO behaviour change): log EXACTLY
/// one greppable line naming the colour space attached to the wgpu/FemtoVG `CAMetalLayer` that Slint
/// renders into. This is the field evidence deciding the display-transform architecture: a non-nil colour
/// space on the Metal layer means macOS colour-matches our frames to the screen (the A/A+/B question);
/// `nil` means the OS does no matching (device RGB). Reached from the post-show probe timer (main.rs) with
/// the winit content NSView pointer: view → `window` → `contentView` → root `CALayer` → a depth-≤3
/// sublayer walk for a `CAMetalLayer` (objc `isKindOfClass:`), then its `colorspace` (a GETTER property —
/// NOT owned, so NEVER released) → `CGColorSpaceCopyName` (a Copy — released) or, if unnamed, the
/// `CGColorSpaceCopyICCData` + `icc_description` fallback (the CFData is a Copy — released). FULLY
/// DEFENSIVE: any null/missing class/selector/step degrades to the "probe failed (<step>)" line, never a
/// panic. Zero new deps — the objc runtime + CoreGraphics/CoreFoundation are already linked (mac_clipboard
/// / detect_monitor_icc). The msgSend shims reuse the transmute idiom from `clipboard.rs`'s `mac_clipboard`
/// module (one zero-arg `objc_msgSend` transmuted per call shape). Cannot run on this Windows host —
/// verified only by `cargo check --target aarch64-apple-darwin`.
#[cfg(target_os = "macos")]
pub(crate) fn probe_metal_layer_colorspace(ns_view: *mut std::ffi::c_void) {
    mac_colorsync::probe(ns_view);
}

#[cfg(target_os = "macos")]
mod mac_colorsync {
    use super::{icc_description, log_event, now_ms};
    use std::ffi::{c_char, c_void, CStr};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Mutex;

    pub(super) type Id = *mut c_void;
    pub(super) type Sel = *mut c_void;
    const UTF8: u32 = 0x0800_0100; // kCFStringEncodingUTF8

    // The objc runtime. `objc_msgSend` is declared ONCE (zero-arg) and transmuted to the right-typed fn
    // pointer at each call shape — on ARM64 args pass in registers, so a right-typed pointer IS the
    // correct ABI. Same-signature re-declares of objc_getClass/sel_registerName/objc_msgSend as
    // `clipboard::mac_clipboard` are identical types → no `clashing_extern_declarations`.
    #[link(name = "objc", kind = "dylib")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend();
    }
    // CoreGraphics / CoreFoundation are already linked by detect_monitor_icc; re-linking is idempotent.
    // Signatures for the shared symbols (CFRelease, CFDataGet*) match detect_monitor_icc EXACTLY so the
    // clashing-extern lint stays quiet; CGColorSpaceCopy* take `*mut c_void` like the existing ICC arm.
    // v0.9.21 (item 2): + the CREATE side — named spaces (the kCGColorSpace* CFString statics) and
    // ICC-bytes spaces for the CAMetalLayer colorspace tag. Every Create is owned → CFRelease.
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGColorSpaceCopyName(space: *mut c_void) -> *const c_void; // CFStringRef (owned → CFRelease) or null
        fn CGColorSpaceCopyICCData(space: *mut c_void) -> *const c_void; // CFDataRef (owned → CFRelease) or null
        fn CGColorSpaceCreateWithName(name: *const c_void) -> Id; // owned CGColorSpaceRef or null
        fn CGColorSpaceCreateWithICCData(data: *const c_void) -> Id; // owned CGColorSpaceRef or null
        static kCGColorSpaceSRGB: *const c_void; // CFStringRef constants (never released)
        static kCGColorSpaceDisplayP3: *const c_void;
        static kCGColorSpaceAdobeRGB1998: *const c_void;
        static kCGColorSpaceDCIP3: *const c_void;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringGetCString(s: *const c_void, buf: *mut c_char, size: isize, encoding: u32) -> u8;
        fn CFDataGetLength(data: *const c_void) -> isize;
        fn CFDataGetBytePtr(data: *const c_void) -> *const u8;
        fn CFDataCreate(allocator: *const c_void, bytes: *const u8, length: isize) -> *const c_void;
        fn CFRelease(cf: *const c_void);
    }

    pub(super) unsafe fn sel(name: &CStr) -> Sel {
        sel_registerName(name.as_ptr())
    }
    pub(super) unsafe fn msg_id(recv: Id, op: Sel) -> Id {
        let f: unsafe extern "C" fn(Id, Sel) -> Id = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op)
    }
    unsafe fn msg_usize(recv: Id, op: Sel) -> usize {
        let f: unsafe extern "C" fn(Id, Sel) -> usize = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op)
    }
    pub(super) unsafe fn msg_id_at(recv: Id, op: Sel, idx: usize) -> Id {
        let f: unsafe extern "C" fn(Id, Sel, usize) -> Id = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op, idx)
    }
    unsafe fn msg_is_kind(recv: Id, op: Sel, cls: Id) -> bool {
        let f: unsafe extern "C" fn(Id, Sel, Id) -> i8 = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op, cls) != 0
    }
    unsafe fn msg_set_id(recv: Id, op: Sel, val: Id) {
        let f: unsafe extern "C" fn(Id, Sel, Id) = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op, val)
    }

    /// Depth-first (≤ `depth`) search of `layer` + its `sublayers` for a `CAMetalLayer`. Returns the first
    /// match (a live, non-owned layer in the view's layer tree) or null. Selectors are interned by the
    /// runtime, so re-registering per node is cheap.
    unsafe fn find_metal(layer: Id, metal_cls: Id, depth: u32) -> Id {
        if layer.is_null() {
            return std::ptr::null_mut();
        }
        if msg_is_kind(layer, sel(c"isKindOfClass:"), metal_cls) {
            return layer;
        }
        if depth == 0 {
            return std::ptr::null_mut();
        }
        let subs = msg_id(layer, sel(c"sublayers")); // NSArray<CALayer*>* getter — not owned
        if subs.is_null() {
            return std::ptr::null_mut();
        }
        let n = msg_usize(subs, sel(c"count"));
        for k in 0..n {
            let child = msg_id_at(subs, sel(c"objectAtIndex:"), k);
            let hit = find_metal(child, metal_cls, depth - 1);
            if !hit.is_null() {
                return hit;
            }
        }
        std::ptr::null_mut()
    }

    /// Read a CFString into an owned Rust String via `CFStringGetCString` (UTF-8, 256-byte buffer). None on
    /// a null string or a failed/empty conversion.
    unsafe fn cfstring_to_string(s: *const c_void) -> Option<String> {
        if s.is_null() {
            return None;
        }
        let mut buf = [0i8; 256];
        if CFStringGetCString(s, buf.as_mut_ptr(), buf.len() as isize, UTF8) == 0 {
            return None;
        }
        let out = CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned();
        (!out.is_empty()).then_some(out)
    }

    /// v0.9.21 (item 2): the view → window → contentView → root-CALayer → CAMetalLayer walk, shared
    /// by the probe AND the colorspace-apply path. Every step nil-checked; `Err` names the step.
    pub(super) unsafe fn metal_layer_of_view(ns_view: Id) -> Result<Id, &'static str> {
        if ns_view.is_null() {
            return Err("ns_view null");
        }
        // view → window → contentView → root CALayer; fall back to the view's own layer at any nil step.
        let window = msg_id(ns_view, sel(c"window"));
        let content = if window.is_null() {
            std::ptr::null_mut()
        } else {
            msg_id(window, sel(c"contentView"))
        };
        let start = if content.is_null() { ns_view } else { content };
        let root_layer = msg_id(start, sel(c"layer"));
        if root_layer.is_null() {
            return Err("no layer");
        }
        let metal_cls = objc_getClass(c"CAMetalLayer".as_ptr());
        if metal_cls.is_null() {
            return Err("no CAMetalLayer class");
        }
        let metal = find_metal(root_layer, metal_cls, 3);
        if metal.is_null() {
            return Err("no metal layer");
        }
        Ok(metal)
    }

    /// Walk the NSView's layer tree for the CAMetalLayer and log its colour space. One line, always.
    pub(super) fn probe(ns_view: Id) {
        unsafe {
            let metal = match metal_layer_of_view(ns_view) {
                Ok(m) => m,
                Err(step) => {
                    log_event(&format!("metal layer colorspace: probe failed ({step})"));
                    return;
                }
            };
            // `colorspace` is a GETTER property (CGColorSpaceRef, owned by the layer) — NOT released here.
            let cs = msg_id(metal, sel(c"colorspace"));
            if cs.is_null() {
                log_event("metal layer colorspace: nil (no OS colour matching)");
                return;
            }
            // Prefer the human-readable CG name (e.g. kCGColorSpaceDisplayP3) — it's a Copy → release it.
            let name_ref = CGColorSpaceCopyName(cs);
            if !name_ref.is_null() {
                let name = cfstring_to_string(name_ref);
                CFRelease(name_ref);
                if let Some(n) = name {
                    log_event(&format!("metal layer colorspace: {n}"));
                    return;
                }
            }
            // Fallback: the raw ICC bytes → our own parser. CGColorSpaceCopyICCData is a Copy → release it.
            let data = CGColorSpaceCopyICCData(cs);
            if !data.is_null() {
                let len = CFDataGetLength(data);
                let ptr = CFDataGetBytePtr(data);
                let name = if len > 0 && !ptr.is_null() {
                    icc_description(std::slice::from_raw_parts(ptr, len as usize))
                } else {
                    None
                };
                CFRelease(data);
                if let Some(n) = name.filter(|d| !d.is_empty()) {
                    log_event(&format!("metal layer colorspace: {n}"));
                    return;
                }
            }
            log_event("metal layer colorspace: probe failed (unnamed colorspace)");
        }
    }

    // ── v0.9.21 (item 2, owner ruling A+): TAG the CAMetalLayer with the OUTPUT gamut ──
    // The probe found "metal layer colorspace: kCGColorSpaceSRGB" on the tester's machine while
    // Falcon writes OUTPUT-GAMUT pixels → ColorSync re-converted them as sRGB (oversaturation vs
    // Preview). Tagging the layer to MATCH the selected output gamut makes ColorSync's display
    // match interpret our frames correctly (identity when the display profile IS the tagged space —
    // the tester's Custom/auto-detect path by construction). The CM chain itself is untouched.

    /// The ACTIVE custom output profile's raw ICC bytes (stashed by `install_custom_icc`), so the
    /// layer tag uses the SAME bytes Falcon's colour chain parsed — exact match by construction.
    static CUSTOM_ICC: Mutex<Option<std::sync::Arc<[u8]>>> = Mutex::new(None);
    pub(super) fn stash_custom_icc(bytes: &[u8]) {
        *CUSTOM_ICC.lock().unwrap_or_else(|e| e.into_inner()) = Some(bytes.to_vec().into());
    }

    /// (target key we last applied, our RETAINED +1 CGColorSpaceRef as usize). Keeping our own +1
    /// alive guarantees address uniqueness for the "did the tag stick" pointer compare below (the
    /// object can never be deallocated and its address reused while we hold it); it is released
    /// only when replaced by the next set.
    static LAST_SET: Mutex<(String, usize)> = Mutex::new((String::new(), 0));
    /// The last logged outcome (change-only logging — a resize storm re-checking the tag stays silent).
    static LAST_OUTCOME: Mutex<String> = Mutex::new(String::new());
    /// Rate limiter for the "re-applied" line (a live resize could re-assert per event).
    static REAPPLY_LOG_MS: AtomicU64 = AtomicU64::new(0);

    fn outcome_changed(key: &str) -> bool {
        let mut g = LAST_OUTCOME.lock().unwrap_or_else(|e| e.into_inner());
        if *g == key {
            false
        } else {
            *g = key.to_string();
            true
        }
    }

    /// Build the owned (+1) CGColorSpaceRef for an output-gamut index → `(space, key, log desc)`.
    ///
    /// TRC-match ledger (vs falcon-color's encoding — verified against falcon-color/src/lib.rs):
    ///   0 sRGB       → kCGColorSpaceSRGB          EXACT (sRGB piecewise TRC, D65, sRGB primaries).
    ///   1 Display P3 → kCGColorSpaceDisplayP3     EXACT (P3-D65 primaries + the sRGB transfer —
    ///                                             falcon-color's DisplayP3 arm is exactly that).
    ///   2 Adobe RGB  → kCGColorSpaceAdobeRGB1998  EXACT (gamma 563/256 = ADOBE_GAMMA, D65).
    ///   3 Rec.2020   → EXACT ICC BYTES            no CG named space matches: falcon-color encodes
    ///                                             2020 primaries + the sRGB piecewise transfer,
    ///                                             while kCGColorSpaceITUR_2020 uses the BT.2020
    ///                                             camera OETF (materially different shadows) — so
    ///                                             we hand CG falcon_color::icc_bytes_for_gamut's
    ///                                             serialization of our exact encoding.
    ///   5 DCI-P3     → kCGColorSpaceDCIP3         EXACT encoding (P3 primaries, γ2.6, DCI white =
    ///                                             the RP 431-2 arm). HONEST CAVEAT: ColorSync
    ///                                             matches media-relative, mapping the DCI white to
    ///                                             the display's white; Falcon's absolute-XYZ intent
    ///                                             holds exactly only when the physical display IS
    ///                                             DCI-white (then the match is ~identity).
    ///   6 P3 gamma 2.2 → EXACT ICC BYTES          P3-D65 with plain gamma 563/256.
    ///   4 Custom     → EXACT ICC BYTES            the SAME file bytes install_custom_icc loaded
    ///                                             (keyed by custom_profile_gen so a reload re-tags).
    unsafe fn create_target(gamut: i32) -> Result<(Id, String, String), String> {
        unsafe fn named(name_ref: *const c_void, label: &str, key: &str) -> Result<(Id, String, String), String> {
            let cs = CGColorSpaceCreateWithName(name_ref);
            if cs.is_null() {
                return Err(format!("CG refused named space {label}"));
            }
            Ok((cs, key.to_string(), format!("{label} (output gamut match)")))
        }
        unsafe fn from_icc(bytes: &[u8], key: String, desc: String) -> Result<(Id, String, String), String> {
            let data = CFDataCreate(std::ptr::null(), bytes.as_ptr(), bytes.len() as isize);
            if data.is_null() {
                return Err("CFDataCreate failed".into());
            }
            let cs = CGColorSpaceCreateWithICCData(data);
            CFRelease(data);
            if cs.is_null() {
                return Err(format!("CG rejected ICC bytes ({key})"));
            }
            Ok((cs, key, desc))
        }
        use falcon_color::Gamut;
        match Gamut::from_i32(gamut) {
            Gamut::Srgb if gamut != 0 => Err(format!("unknown gamut index {gamut}")),
            Gamut::Srgb => named(kCGColorSpaceSRGB, "kCGColorSpaceSRGB", "srgb"),
            Gamut::DisplayP3 => named(kCGColorSpaceDisplayP3, "kCGColorSpaceDisplayP3", "p3"),
            Gamut::AdobeRgb => named(kCGColorSpaceAdobeRGB1998, "kCGColorSpaceAdobeRGB1998", "adobergb"),
            Gamut::DciP3 => named(kCGColorSpaceDCIP3, "kCGColorSpaceDCIP3", "dcip3"),
            Gamut::Rec2020 => {
                let bytes = falcon_color::icc_bytes_for_gamut(Gamut::Rec2020)
                    .ok_or_else(|| "no Rec.2020 ICC bytes".to_string())?;
                from_icc(
                    &bytes,
                    "rec2020-icc".into(),
                    "exact Rec.2020 ICC (sRGB-transfer encoding; no CG named space matches)".into(),
                )
            }
            Gamut::P3Gamma22 => {
                let bytes = falcon_color::icc_bytes_for_gamut(Gamut::P3Gamma22)
                    .ok_or_else(|| "no P3 gamma 2.2 ICC bytes".to_string())?;
                from_icc(&bytes, "p3-gamma22-icc".into(), "exact P3 gamma 2.2 ICC (D65)".into())
            }
            Gamut::Custom => {
                let gen = falcon_color::custom_profile_gen();
                let bytes = CUSTOM_ICC.lock().unwrap_or_else(|e| e.into_inner()).clone();
                let bytes = bytes.ok_or_else(|| "no custom ICC bytes stashed".to_string())?;
                from_icc(
                    &bytes,
                    format!("custom-icc#{gen}"),
                    format!("the loaded custom profile's ICC bytes (gen {gen})"),
                )
            }
            Gamut::SourceIcc(_) => Err(format!("unknown gamut index {gamut}")),
        }
    }

    /// Tag the live CAMetalLayer's `colorspace` to match output gamut `gamut`. Cheap + coalesced:
    /// when the layer still carries the exact object we last set for the same target, this is a
    /// pointer compare and one released temp. Logs ONLY on change — "applied <desc>" for a new
    /// target, "re-applied <desc>" (≤1 line/s) when the backend reset the tag and we re-asserted
    /// (the next tester log then proves whether the tag sticks across resizes/fullscreen), and an
    /// honest "apply failed (<step>)" once per distinct failure. Never panics; every step nil-checked.
    pub(super) fn apply(ns_view: Id, gamut: i32) -> crate::mac_experiment::ColourTagResult {
        use crate::mac_experiment::ColourTagResult::*;
        unsafe {
            let metal = match metal_layer_of_view(ns_view) {
                Ok(m) => m,
                Err(step) => {
                    if outcome_changed(&format!("fail:{step}")) {
                        log_event(&format!("metal layer colorspace: apply failed ({step})"));
                    }
                    return SurfaceUnavailable;
                }
            };
            let (cs, key, desc) = match create_target(gamut) {
                Ok(t) => t,
                Err(step) => {
                    if outcome_changed(&format!("fail:{step}")) {
                        log_event(&format!("metal layer colorspace: apply failed ({step})"));
                    }
                    return TargetRejected;
                }
            };
            // Stuck check: same target AND the layer still holds the exact object we set → no-op.
            let current = msg_id(metal, sel(c"colorspace")) as usize;
            {
                let last = LAST_SET.lock().unwrap_or_else(|e| e.into_inner());
                if last.0 == key && last.1 != 0 && last.1 == current {
                    CFRelease(cs as *const c_void); // drop the freshly-built duplicate
                    return Applied;
                }
            }
            // Set (the layer retains its own reference) + swap our +1 bookkeeping.
            msg_set_id(metal, sel(c"setColorspace:"), cs);
            let (was_key, was_ptr) = {
                let mut last = LAST_SET.lock().unwrap_or_else(|e| e.into_inner());
                std::mem::replace(&mut *last, (key.clone(), cs as usize))
            };
            if was_ptr != 0 {
                CFRelease(was_ptr as *const c_void);
            }
            if was_key == key {
                // Same target re-asserted — the backend had replaced/reset the layer's colorspace.
                let now = now_ms();
                if now.saturating_sub(REAPPLY_LOG_MS.load(Ordering::Relaxed)) >= 1000 {
                    REAPPLY_LOG_MS.store(now, Ordering::Relaxed);
                    log_event(&format!("metal layer colorspace: re-applied {desc}"));
                }
            } else if outcome_changed(&format!("ok:{key}")) {
                log_event(&format!("metal layer colorspace: applied {desc}"));
            }
            Applied
        }
    }
}

/// v0.9.21 (item 2): tag Slint's CAMetalLayer with the CGColorSpace matching output gamut `gamut`.
/// See `mac_colorsync::apply` for the TRC-match ledger + logging contract.
#[cfg(target_os = "macos")]
pub(crate) fn apply_metal_layer_colorspace(ns_view: *mut std::ffi::c_void, gamut: i32) -> crate::mac_experiment::ColourTagResult {
    let applied = mac_colorsync::apply(ns_view, gamut);
    METAL_TAG_RETRY.with(|p| p.borrow_mut().record(ns_view as usize, applied));
    applied
}
#[cfg(target_os = "macos")]
thread_local! {
    static METAL_TAG_RETRY: std::cell::RefCell<crate::mac_experiment::ColourTagRetry> = Default::default();
}
#[cfg(target_os = "macos")]
pub(crate) fn retry_metal_layer_colorspace(ns_view: *mut std::ffi::c_void, gamut: i32) {
    if METAL_TAG_RETRY.with(|p| p.borrow().pending(ns_view as usize))
        && apply_metal_layer_colorspace(ns_view, gamut) == crate::mac_experiment::ColourTagResult::Applied
    {
        log_event("metal layer colorspace: recovered after the drawing surface became available");
    }
}
/// v0.9.21 (item 2): stash the ACTIVE custom output profile's raw ICC bytes (called by
/// `install_custom_icc`) so the layer tag can use the SAME bytes the colour chain parsed.
#[cfg(target_os = "macos")]
pub(crate) fn set_active_custom_icc_bytes(bytes: &[u8]) {
    mac_colorsync::stash_custom_icc(bytes);
}
/// v0.9.21 (item 3): vertically center the traffic-light cluster in the `bar_h`-pt title bar.
/// v0.9.59 (S3): …and horizontally equalize its left inset with that vertical padding, clamped
/// inside `leading_inset` (the LIVE `titlebar-leading-inset` property — pass it, never a literal).
///
/// v0.9.65 (mac fullscreen chrome): …and FIRST put the cluster where this posture says it lives.
/// The two halves are one entry point deliberately — the order is load-bearing (adopt, THEN place:
/// `center` reads each button's CURRENT superview and converts through it, so it re-derives the
/// right frame for whichever parent the button just landed in) and a call site that could get the
/// order wrong is a bug waiting to happen. `immersive` is Falcon's chrome-down flag; the fullscreen
/// half is read live off the window itself. See [`mac_cluster_posture`] for the whole ruling,
/// the rejected alternatives and the L43 demotion enumeration.
///
/// v0.9.67 (a): …and the inputs are REMEMBERED here, so the AppKit notification observer — which
/// runs after the fullscreen transition completes and has no way to read a Slint property from an
/// AppKit frame — can re-run the same pass with the same answers. See
/// [`mac_titlebar::install_fullscreen_observers`].
///
/// v0.9.69 (§8b): the `revealed` input is gone with the reveal it named — see
/// [`mac_cluster_posture`]. `immersive` is now the whole of Falcon's half of the decision.
#[cfg(target_os = "macos")]
pub(crate) fn apply_mac_window_chrome(
    ns_view: *mut std::ffi::c_void,
    immersive: bool,
    bar_h: f64,
    leading_inset: f64,
) {
    // The title-bar slot (the separate bar of the diagnostic mode `candidate`, or a probe) has its own host: macOS
    // places the window buttons there. Everything below is the bar inside the window's, a normal build's from its
    // first pass.
    if crate::mac_experiment::native_host() {
        crate::mac_experiment::apply(immersive);
        return;
    }
    mac_titlebar::remember_inputs(ns_view, immersive, bar_h, leading_inset);
    // v0.9.67 (fix tail, C-Y-4): the two passes now REPORT, and the one observability line is
    // composed from both — a `center` refusal (and its later resolution) is field-visible instead of
    // hiding behind a line written before it happened.
    // v0.9.68 (§7 P1/P3): …and the EFFECTIVE posture travels with it, so the achieved-geometry line
    // names the arm that actually placed the buttons — including a §6b demotion, which turns a
    // requested `Held` into a `Released` inside the posture pass.
    let pass = mac_titlebar::apply_posture(ns_view, immersive);
    // v0.9.69 (§8b): `center` is told whether the window is fullscreen as well as which posture the
    // pass settled on, because the two together are the placement decision (`mac_cluster_placement`)
    // — and both numbers are already in hand, so the objc round-trip is not paid twice. They are
    // remembered for the moments that only place the buttons (`MacWindowMoment::Placement`).
    let placement = pass.as_ref().map(|p| (p.os_fullscreen, p.posture));
    mac_titlebar::remember_placement(placement);
    let centered = mac_titlebar::center(ns_view, placement, bar_h, leading_inset);
    mac_titlebar::remember_center(centered);
    mac_titlebar::log_posture_line(pass.map(|p| p.line), centered);
}

/// What the last pass over the three window buttons did, as its log word (`center=`): "ok" when it placed them in
/// Falcon's bar, "not-ours" when they are AppKit's to place (released to its strip in the Mac's full screen),
/// "refused" when a placing pass could not place; `None` when no pass has run. The launch check of the bar inside the window reports
/// it (`mac_experiment::LaunchBar::Window`).
#[cfg(target_os = "macos")]
pub(crate) fn mac_window_buttons_verdict() -> Option<&'static str> {
    mac_titlebar::last_center()
}

/// v0.9.67 (a): arm the NSWindow notification observers that place the window buttons again (the moments of
/// `window_chrome::MAC_WINDOW_BUTTON_MOMENTS`: the full-screen ends run the posture pass, the key, main and Dock
/// moments only the placement, and from the window's close on none runs anything). Idempotent, called once from the
/// post-show probe with the live NSView. Returns false (and logs) on any objc surprise; the buttons are then placed
/// only by the other callers of the pass (the first pass after the window appears, every `Resized`, Falcon's own
/// full-screen edges and its poll while the Mac's own full screen is on).
#[cfg(target_os = "macos")]
pub(crate) fn install_mac_fullscreen_observers(ns_view: *mut std::ffi::c_void) -> bool {
    if crate::mac_experiment::native_host() { return true; } // the title-bar slot's host observes its own notifications
    mac_titlebar::install_fullscreen_observers(ns_view)
}

// ───────────────────────── v0.9.21 (item 3): macOS traffic-light centering ─────────────────────────
// No repositioning code existed: with the v0.9.11 native-titlebar attributes (titlebar_transparent +
// fullsize_content_view) AppKit draws the close/miniaturize/zoom cluster at its DEFAULT ~28-pt-bar
// position while Falcon's bar is 44 px (logical pt) tall — the cluster rides high. Fix: fetch the
// three standardWindowButton views and shift their frame ORIGIN so the cluster is vertically
// centered in the top bar_h points of the window, keeping AppKit's horizontal spacing (x untouched).
// AppKit resets button frames on window resize and fullscreen transitions, so the caller re-applies
// from the Resized hook + post-show (cheap: four objc calls per button). House style: raw objc
// shims like mac_colorsync (whose Id/Sel + sel/msg_id/msg_id_at helpers are reused). ABI note: the
// CGRect/CGPoint by-value shapes ride plain objc_msgSend — correct on arm64 (HFAs of ≤4 doubles
// pass/return in v-registers), which is the branch's ONLY Mac target (aarch64-apple-darwin);
// x86_64-apple-darwin would need objc_msgSend_stret for the CGRect return.
#[cfg(target_os = "macos")]
mod mac_titlebar {
    use super::log_event;
    use super::mac_colorsync::{msg_id, msg_id_at, sel, Id, Sel};
    use super::{traffic_light_origin_y, traffic_light_window_y};
    use std::ffi::c_void;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        w: f64,
        h: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    // v0.9.68 (§7 P2/P5(5)): + `objc_getClass` (the NSApp fallback's entry point) and
    // `object_getClassName` (the band's class, logged as CONFIRMATION — never a gate; see
    // `identify_band`). Both re-declared at the SAME signatures `mac_colorsync` uses, so the
    // clashing-extern lint stays quiet exactly as the module note above promises.
    #[link(name = "objc", kind = "dylib")]
    extern "C" {
        fn objc_msgSend();
        fn objc_getClass(name: *const std::ffi::c_char) -> Id;
        fn object_getClassName(obj: Id) -> *const std::ffi::c_char;
    }
    unsafe fn msg_rect(recv: Id, op: Sel) -> CGRect {
        let f: unsafe extern "C" fn(Id, Sel) -> CGRect =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op)
    }
    unsafe fn msg_bool(recv: Id, op: Sel) -> bool {
        let f: unsafe extern "C" fn(Id, Sel) -> i8 =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op) != 0
    }
    unsafe fn msg_point_from_view(recv: Id, op: Sel, p: CGPoint, view: Id) -> CGPoint {
        let f: unsafe extern "C" fn(Id, Sel, CGPoint, Id) -> CGPoint =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op, p, view)
    }
    /// v0.9.62 (audit J11): the OTHER direction — `convertPoint:toView:` with `nil` = "into WINDOW
    /// BASE coordinates". Same C shape as `msg_point_from_view`; a separate name so a call site
    /// cannot pick the wrong selector by accident.
    unsafe fn msg_point_to_view(recv: Id, op: Sel, p: CGPoint, view: Id) -> CGPoint {
        let f: unsafe extern "C" fn(Id, Sel, CGPoint, Id) -> CGPoint =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op, p, view)
    }
    unsafe fn msg_set_point(recv: Id, op: Sel, p: CGPoint) {
        let f: unsafe extern "C" fn(Id, Sel, CGPoint) =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op, p)
    }
    /// v0.9.69 tail (T2): `setFrame:` — the whole rect by value. Same 4-double HFA ABI note as
    /// `msg_rect`/`msg_rect_to_view`: passed in v0-v3 on arm64, this branch's only Mac target.
    unsafe fn msg_set_rect(recv: Id, op: Sel, r: CGRect) {
        let f: unsafe extern "C" fn(Id, Sel, CGRect) =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op, r)
    }
    /// v0.9.65: the four extra call shapes the fullscreen posture needs. Same one-declaration /
    /// transmute-per-shape idiom as everything above (correct ABI on arm64, the branch's only Mac
    /// target); no new symbols, no new crates.
    unsafe fn msg_usize(recv: Id, op: Sel) -> usize {
        let f: unsafe extern "C" fn(Id, Sel) -> usize =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op)
    }
    unsafe fn msg_void(recv: Id, op: Sel) {
        let f: unsafe extern "C" fn(Id, Sel) = std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op)
    }
    unsafe fn msg_set_id(recv: Id, op: Sel, val: Id) {
        let f: unsafe extern "C" fn(Id, Sel, Id) =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op, val)
    }
    unsafe fn msg_set_bool(recv: Id, op: Sel, val: bool) {
        // BOOL is a signed char on arm64 — pass 0/1 explicitly rather than trusting a bool repr.
        let f: unsafe extern "C" fn(Id, Sel, i8) =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op, i8::from(val))
    }
    /// v0.9.68 (§7 P1): `convertRect:toView:` — a whole RECT into another view's space (`nil` =
    /// WINDOW BASE, which is always y-up whatever the view's own flippedness). A rect conversion
    /// rather than two point conversions is the flipped-coordinate correction of P1: AppKit maps the
    /// whole rectangle, so `origin.y + size.h` is the TOP edge in window base by construction, with
    /// no `isFlipped` branch of ours to get backwards (cf. `traffic_light_origin_y`, which needs the
    /// branch precisely because it converts a bare point). CGRect is a 4-double HFA — passed and
    /// returned in v0-v3 on arm64, the same ABI note as `msg_rect` above.
    unsafe fn msg_rect_to_view(recv: Id, op: Sel, r: CGRect, view: Id) -> CGRect {
        let f: unsafe extern "C" fn(Id, Sel, CGRect, Id) -> CGRect =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op, r, view)
    }
    /// v0.9.68 (§7 P2): CGFloat getters/setters — `alphaValue` / `setAlphaValue:`. CGFloat is f64 on
    /// arm64 (the branch's only Mac target).
    unsafe fn msg_double(recv: Id, op: Sel) -> f64 {
        let f: unsafe extern "C" fn(Id, Sel) -> f64 =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op)
    }
    unsafe fn msg_set_double(recv: Id, op: Sel, val: f64) {
        let f: unsafe extern "C" fn(Id, Sel, f64) =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op, val)
    }
    /// v0.9.68 (§7 P2/P5(5)): an object's class name, for CONFIRMATION in the log. Never a gate.
    unsafe fn class_name_of(obj: Id) -> String {
        if obj.is_null() {
            return "nil".to_string();
        }
        let p = object_getClassName(obj);
        if p.is_null() {
            return "?".to_string();
        }
        std::ffi::CStr::from_ptr(p).to_string_lossy().into_owned()
    }

    /// v0.9.68 (§7 P5(5)): the `ns_view == contentView` question, asked ONCE. Every geometry line in
    /// this module converts through the window's `contentView` while every caller hands us winit's
    /// `ns_view`, and the two being the same object has been an ASSUMPTION since v0.9.21 — never
    /// verified, never logged. One line at the first `center` settles it for the tester log.
    static NS_VIEW_CHECKED: AtomicBool = AtomicBool::new(false);

    // ── v0.9.67 (e): THE SPLIT LAST_FAIL ────────────────────────────────────────────────────────
    // v0.9.65 shared ONE `LAST_FAIL` between the two passes, and each pass CLEARS it on success.
    // `apply_mac_window_chrome` runs them back to back, so a posture that failed every pass while
    // `center` succeeded every pass logged its failure exactly ONCE, ever: the clear wiped the
    // memo, the next failure compared equal to an empty string, printed… and was wiped again. In
    // the field that reads as "it failed once at boot and recovered", which is the opposite of the
    // truth. Two memos, one per pass, so neither can mask nor un-say the other's failures.
    static LAST_FAIL_POSTURE: Mutex<String> = Mutex::new(String::new());
    static LAST_FAIL_CENTER: Mutex<String> = Mutex::new(String::new());

    /// Change-only failure line for the POSTURE pass.
    fn fail_posture(step: &str) {
        let mut g = LAST_FAIL_POSTURE.lock().unwrap_or_else(|e| e.into_inner());
        if *g != step {
            *g = step.to_string();
            log_event(&format!("titlebar: posture failed ({step})"));
        }
    }

    /// v0.9.67 (e): one button's facts for the posture line. `ours` = its superview IS our content
    /// view right now, read back off the object rather than assumed.
    ///
    /// v0.9.69 (§8b): the second fact — hidden — is GONE, because the state it reported cannot
    /// happen any more. With `HeldHidden` deleted there is no posture in which Falcon holds an
    /// invisible window control, and every pass now asserts `setHidden:NO` on all three buttons
    /// whatever arm it takes. The `/shown` half of the token is kept verbatim so a tester's existing
    /// greps still match, and it is now STRUCTURAL rather than observed: a line that could say
    /// `ours/hidden` was a line describing the S2 write, and that write no longer exists.
    fn fmt_btn(ours: bool) -> &'static str {
        if ours {
            "ours/shown"
        } else {
            "appkit/shown"
        }
    }

    /// Change-only failure line for the CENTER pass. The wording is v0.9.65's, unchanged, because
    /// this is the pass that owned it — a field log's existing greps keep working.
    fn fail(step: &str) {
        let mut g = LAST_FAIL_CENTER.lock().unwrap_or_else(|e| e.into_inner());
        if *g != step {
            *g = step.to_string();
            log_event(&format!("titlebar: reposition failed ({step})"));
        }
    }

    // ── v0.9.67 (a): THE LAST INPUTS, so a notification can re-run the pass ─────────────────────
    // The observer below fires from AppKit AFTER a fullscreen transition completes (and at the other
    // moments of `window_chrome::MAC_WINDOW_BUTTON_MOMENTS`, none of which changes these inputs), in a
    // frame that must not read a Slint property (mac_menu's house rule, and there is no `MainWindow` reachable
    // from an ObjC callback anyway). So `apply_mac_window_chrome` records what it was told on every
    // UI-thread pass and the observer replays THOSE answers. That is sound because the flag it
    // replays cannot have changed across the transition it is reporting: `immersive` is set by
    // Falcon before it asks AppKit for the transition (and by the tick's reconciliation after).
    // Everything genuinely volatile — the styleMask, each button's superview, the window frame — is
    // read LIVE inside the pass, as it always was. The moments that only place the buttons
    // (`MacWindowMoment::Placement`) run no pass: `center` takes the full-screen state and the posture
    // the last pass settled (`LAST_PLACEMENT`, below), not the live styleMask; it still reads the
    // window frame and each button's superview live.
    // v0.9.69 (§8b): `LAST_REVEALED` is gone with the reveal — one fewer replayed flag, and one
    // fewer way for the replay to disagree with the screen.
    static LAST_VIEW: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    static LAST_IMMERSIVE: AtomicBool = AtomicBool::new(false);
    /// `f64::to_bits` — an atomic float is not const-constructible and this needs no arithmetic.
    static LAST_BAR_H: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    static LAST_INSET: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

    pub(super) fn remember_inputs(
        ns_view: *mut c_void,
        immersive: bool,
        bar_h: f64,
        leading_inset: f64,
    ) {
        LAST_VIEW.store(ns_view as usize, Ordering::Relaxed);
        LAST_IMMERSIVE.store(immersive, Ordering::Relaxed);
        LAST_BAR_H.store(bar_h.to_bits(), Ordering::Relaxed);
        LAST_INSET.store(leading_inset.to_bits(), Ordering::Relaxed);
    }

    /// The last posture pass's answer for `center` (whether the window is in the Mac's own full screen, and the
    /// posture the pass settled on; `None` when it bailed before reading them): the placement the moments that only
    /// place the buttons replay (`MacWindowMoment::Placement`), so they place them as the last posture pass would.
    static LAST_PLACEMENT: Mutex<Option<(bool, super::MacClusterPosture)>> = Mutex::new(None);

    pub(super) fn remember_placement(placement: Option<(bool, super::MacClusterPosture)>) {
        *LAST_PLACEMENT.lock().unwrap_or_else(|e| e.into_inner()) = placement;
    }

    fn last_placement() -> Option<(bool, super::MacClusterPosture)> {
        *LAST_PLACEMENT.lock().unwrap_or_else(|e| e.into_inner())
    }

    // ── v0.9.67 (a): OWN THE EDGE ───────────────────────────────────────────────────────────────
    // THE MECHANISM THIS CLOSES (round-6 §4, H1 — the top-ranked explanation of BOTH S2 and S3):
    // the adoption's only edge was the `Resized` hook, and AppKit re-hosts `NSTitlebarContainerView`
    // — our three adopted buttons included — into its fullscreen toolbar window as part of the SAME
    // transition. Nothing of ours ran afterwards, so the adoption was silently undone while our
    // `setHidden:YES` stuck to the objects AppKit took back: the immersive arm revealed an EMPTY
    // strip (S2) and the chrome-up arm got its lights back in AppKit's strip, pre-v0.9.65 verbatim
    // (S3). "Every one of those edges produces a Resized" was the load-bearing, device-unverifiable
    // claim; S3 proves it is at best racy.
    //
    // The fix is to stop guessing the ordering and let AppKit say when it is DONE:
    // `NSWindowDidEnterFullScreenNotification` / `NSWindowDidExitFullScreenNotification` are posted
    // after the transition completes, on the main thread, by the window itself. We observe both,
    // scoped to OUR window (`object:`), and re-run the posture pass there. The same observer also
    // takes the window becoming and ceasing to be the key and the main window and its return from
    // the Dock (MACTOP and MACTOPFIX, 8 December 2026; the whole list, and what each moment runs, is
    // `window_chrome::MAC_WINDOW_BUTTON_MOMENTS`): macOS lays the title bar out again at those too and
    // puts the buttons back at its own place, as Electron's window delegate and Tauri found. Those
    // moments only PLACE the buttons again (`center`, with the full-screen state and posture the last
    // posture pass settled, remembered; it skips where that posture left the buttons to AppKit's strip,
    // and can refuse), so Apple's strip in the Mac's own full screen changes exactly when it did before
    // them. From the window's close (`NSWindowWillCloseNotification`) no moment runs anything; whether
    // AppKit posts it before or after the window stops being the key and the main window is not known,
    // so a key or main moment that comes first still places the buttons. The other callers of the
    // posture pass stay as they were (the first pass after the window appears, every `Resized`,
    // Falcon's own full-screen edges, the poll while the Mac's own full screen is on): they are
    // idempotent and re-derive everything live, and if the observer fails to install they still run.
    //
    // House style follows `mac_menu`: an objc2 `ClassBuilder` NSObject subclass with one selector,
    // `catch_unwind`-wrapped (a Rust panic must not unwind an ObjC frame), retained for the process
    // lifetime — `NSNotificationCenter` holds its observers WEAKLY under ARC-era rules and, more to
    // the point, an observer we dropped would be a dangling receiver.
    static OBSERVER_INSTALLED: AtomicBool = AtomicBool::new(false);

    thread_local! {
        static OBSERVER: std::cell::RefCell<Option<objc2::rc::Retained<objc2::runtime::AnyObject>>> =
            const { std::cell::RefCell::new(None) };
        /// Which pass each notification runs, and whether the window has begun to close.
        static MOMENTS: std::cell::RefCell<crate::window_chrome::MacWindowMoments> =
            std::cell::RefCell::new(Default::default());
    }

    /// The notification callback. Asks `MacWindowMoments` what the notification runs, by its name: the
    /// posture pass (the full-screen ends) with the inputs the last UI-thread pass recorded, the styleMask
    /// it branches on read live, so this is simply "the pass, now that AppKit has finished moving
    /// things"; or only the buttons' placement (the key, main and Dock moments) by the full-screen state
    /// and posture the last posture pass settled (`LAST_PLACEMENT`), which `center` skips where that
    /// posture left the buttons to AppKit's strip and can refuse; or nothing (the window's close, and
    /// every moment after it).
    extern "C" fn fs_note_cb(
        _this: *mut objc2::runtime::AnyObject,
        _cmd: objc2::runtime::Sel,
        note: *mut objc2::runtime::AnyObject,
    ) {
        use crate::window_chrome::MacWindowMoment;
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            // SAFETY: AppKit hands the posted NSNotification (or nil); `name` is its NSString.
            let name = unsafe { note.as_ref() }
                .and_then(|note| -> Option<objc2::rc::Retained<objc2_foundation::NSString>> {
                    unsafe { objc2::msg_send_id![note, name] }
                })
                .map(|name| name.to_string())
                .unwrap_or_default();
            let Some(moment) = MOMENTS.with(|m| m.borrow_mut().run(&name)) else { return };
            let view = LAST_VIEW.load(Ordering::Relaxed) as *mut c_void;
            if view.is_null() {
                return; // no pass has run yet — nothing to replay
            }
            let immersive = LAST_IMMERSIVE.load(Ordering::Relaxed);
            let bar_h = f64::from_bits(LAST_BAR_H.load(Ordering::Relaxed));
            let inset = f64::from_bits(LAST_INSET.load(Ordering::Relaxed));
            if moment == MacWindowMoment::Placement {
                let centered = center(view, last_placement(), bar_h, inset);
                remember_center(centered);
                return;
            }
            // v0.9.67 (fix tail, C-Y-4): same pairing as the UI-thread entry point — and this is the
            // pass where `center=refused` matters most, since it runs immediately after the re-host
            // the refusal exists to detect.
            let pass = apply_posture(view, immersive);
            let placement = pass.as_ref().map(|p| (p.os_fullscreen, p.posture));
            remember_placement(placement);
            let centered = center(view, placement, bar_h, inset);
            remember_center(centered);
            log_posture_line(pass.map(|p| p.line), centered);
        }));
        if run.is_err() {
            log_event("titlebar: fullscreen notification handler panicked (recovered)");
        }
    }

    /// Get-or-declare the observer class (idempotent — `get` first, `mac_menu`'s pattern).
    fn observer_class() -> Option<&'static objc2::runtime::AnyClass> {
        use objc2::runtime::{AnyClass, AnyObject, NSObject, Sel};
        use objc2::ClassType; // brings `NSObject::class()` into scope (mac_menu's import)
        if let Some(c) = AnyClass::get("FalconFullScreenObserver") {
            return Some(c);
        }
        let mut b = objc2::declare::ClassBuilder::new("FalconFullScreenObserver", NSObject::class())?;
        unsafe {
            b.add_method(
                objc2::sel!(falconFullScreenChanged:),
                fs_note_cb as extern "C" fn(*mut AnyObject, Sel, *mut AnyObject),
            );
        }
        Some(b.register())
    }

    /// Register for every notification of `window_chrome::MAC_WINDOW_BUTTON_MOMENTS` on OUR window.
    /// Idempotent; every step nil-checked.
    ///
    /// The registration itself rides objc2 rather than this module's raw shims: a four-argument
    /// selector is exactly where a hand-transmuted `objc_msgSend` signature goes wrong silently,
    /// and `mac_menu` already proves the objc2 route in this crate with no new dependency.
    pub(super) fn install_fullscreen_observers(ns_view: *mut c_void) -> bool {
        use objc2::rc::Retained;
        use objc2::runtime::AnyObject;
        if OBSERVER_INSTALLED.load(Ordering::Relaxed) {
            return true;
        }
        unsafe {
            if ns_view.is_null() {
                fail_posture("observer: ns_view null");
                return false;
            }
            let window = msg_id(ns_view, sel(c"window"));
            if window.is_null() {
                fail_posture("observer: no window");
                return false;
            }
            let Some(cls) = observer_class() else {
                fail_posture("observer: class");
                return false;
            };
            let obj: Retained<AnyObject> = objc2::msg_send_id![cls, new];
            let nc: Option<Retained<AnyObject>> =
                objc2::msg_send_id![objc2::class!(NSNotificationCenter), defaultCenter];
            let Some(nc) = nc else {
                fail_posture("observer: defaultCenter");
                return false;
            };
            // The moments are `window_chrome::MAC_WINDOW_BUTTON_MOMENTS` (MACTOP and MACTOPFIX, 8 December
            // 2026): the two full-screen ends (the posture pass), the window becoming and ceasing to be the
            // key and the main window and its return from the Dock (macOS lays the title bar out again at
            // each and puts the buttons back at its own place: only their placement, by the last pass's
            // remembered posture, which can skip or refuse), and its close (from then on, nothing). The callback tells them apart by the notification's name. The NAMES are HAND-WRITTEN LITERALS. Only the NSString
            // *type* comes from the objc2 binding: `objc2-app-kit`'s notification-name constants are
            // not enabled by this crate's feature set, so a typo in a name compiles cleanly and simply
            // never fires. The spelling is therefore load-bearing text, and this is the note that says so.
            for (name, _) in crate::window_chrome::MAC_WINDOW_BUTTON_MOMENTS {
                let ns_name = objc2_foundation::NSString::from_str(name);
                let _: () = objc2::msg_send![
                    &*nc,
                    addObserver: &*obj,
                    selector: objc2::sel!(falconFullScreenChanged:),
                    name: &*ns_name,
                    // Scoped to OUR window — never some other NSWindow's transition.
                    object: window as *mut AnyObject,
                ];
            }
            OBSERVER.with(|c| *c.borrow_mut() = Some(obj));
            OBSERVER_INSTALLED.store(true, Ordering::Relaxed);
            log_event(
                "titlebar: fullscreen observers armed (DidEnter/DidExitFullScreen → posture after AppKit's transition; DidBecome/DidResign Key and Main, DidDeminiaturize → placement; WillClose → none after it)",
            );
            true
        }
    }

    // ───────── v0.9.65 (mac fullscreen chrome): the cluster adoption ─────────
    /// The ONLY state the adoption keeps, and it is bookkeeping, not a latch: per button, the
    /// object we moved and the superview we took it from. `None` = nothing of ours is adopted at
    /// this index. The POSTURE itself is never stored: it is re-derived from the window's live
    /// styleMask on every pass, which is why no way out of fullscreen can leave a stale one behind
    /// (L43).
    ///
    /// ── v0.9.67 (fix tail, O3): STRONG REFERENCES, not raw `usize` ──────────────────────────────
    /// v0.9.65 stored both as plain `usize` so the array could be `Copy` and the static
    /// const-constructible, and that made the whole stash a bet on someone else's retain. The bet
    /// is unsound in exactly the direction this round is about: AppKit re-hosts the buttons into its
    /// fullscreen toolbar window mid-transition (mechanism H1), and if it later drops its reference
    /// to one, our stale address is a freed object that the next pass sends `setHidden:NO` and
    /// `removeFromSuperview` to. `mac_menu` already made this call the other way for the menu bar
    /// (`strong: Vec<Retained<AnyObject>>`, v0.9.61 A2 — "pointer identity is only identity while
    /// the object is alive"), and the same reasoning applies harder here, because these objects
    /// genuinely change hands. Three retains for as long as an adoption is standing; released the
    /// moment the entry is cleared, which every demotion edge does.
    ///
    /// `Retained` is not `Send`, so this cannot be a `static Mutex` — thread-local is the house
    /// pattern for it in this module (see `OBSERVER` above), and it is the correct scope anyway:
    /// every caller is on the AppKit main thread by construction (the UI-thread applier and the
    /// notification callback), because every line of this module messages AppKit.
    /// ── v0.9.69 TAIL, T2 (skeptic B's O-1): …AND THE FRAME IT HAD BEFORE WE TOUCHED IT ──────────
    /// The stash recorded WHERE a button came from and not WHAT IT LOOKED LIKE THERE, and until this
    /// round that omission could not bite: the hand-back only ever ran on a windowed demotion, where
    /// `center` runs on the very same pass (`mac_cluster_placement(false, Released)` is true) and
    /// re-places the cluster into Falcon's 44 pt bar immediately.
    ///
    /// §8b makes the hand-back the STEADY STATE of every immersive entry, and it is exactly the
    /// state `center` now skips (`mac_cluster_placement(true, Released) == false`). `addSubview:`
    /// preserves the view's frame, and the frame it is carrying is the one WE wrote to centre it in
    /// OUR 44 pt bar — so the lights would go home to the stock system strip still wearing Falcon's
    /// geometry, in a container whose own layout nothing has asked to run. Nobody has ever seen this
    /// arm in the field; it is about to run on every ⌘-F.
    ///
    /// So the original frame is read ONCE, at adoption, BEFORE `center` has written anything (the
    /// entry point runs `apply_posture` first and `center` second, which is what makes "before"
    /// true), and written back on the way home. It travels WITH the retains, so it cannot outlive
    /// the object it describes — the same L43(c) reasoning that made the band's saved values a
    /// `Retained` pair.
    struct Adopted {
        btn: objc2::rc::Retained<objc2::runtime::AnyObject>,
        sup: objc2::rc::Retained<objc2::runtime::AnyObject>,
        /// AppKit's own frame for this button in `sup`'s coordinate space, at adoption time.
        home_frame: CGRect,
    }
    type AdoptedPair = Adopted;
    thread_local! {
        static ADOPTED: std::cell::RefCell<[Option<AdoptedPair>; 3]> =
            const { std::cell::RefCell::new([None, None, None]) };
    }
    /// The raw pointer behind a retained handle, in this module's `Id` currency.
    fn ptr_of(r: &objc2::rc::Retained<objc2::runtime::AnyObject>) -> Id {
        objc2::rc::Retained::as_ptr(r) as Id
    }
    /// Retain both halves of an adoption, or neither. `None` on a nil (never reached — both are
    /// nil-checked at the call site — but a stash entry must never be half-built).
    unsafe fn retain_pair(btn: Id, sup: Id, home_frame: CGRect) -> Option<AdoptedPair> {
        let b = objc2::rc::Retained::retain(btn as *mut objc2::runtime::AnyObject)?;
        let s = objc2::rc::Retained::retain(sup as *mut objc2::runtime::AnyObject)?;
        Some(Adopted { btn: b, sup: s, home_frame })
    }
    /// Change-only posture logging (a live-resize storm inside fullscreen stays silent).
    static LAST_POSTURE: Mutex<String> = Mutex::new(String::new());
    /// v0.9.68 (§7 P5(1)): the achieved-geometry line's memo. It REPLACES the `BOOT_LOGGED`-once
    /// mechanism — see `center` for why a boot-once line could not answer the tester's report.
    /// Fix tail T4 (skeptic F's Y1): it holds a coarse KEY, not the line — see `center`.
    static LAST_GEOM: Mutex<String> = Mutex::new(String::new());
    /// v0.9.68 (§7 P2): change-only "which object did we decide is the band, and by which link".
    static LAST_BAND_ID: Mutex<String> = Mutex::new(String::new());

    // ── v0.9.68 (§7 P2): THE BAND WE NEUTRALIZED, AND WHAT IT LOOKED LIKE BEFORE WE TOUCHED IT ───
    /// The AppKit fullscreen band, held STRONGLY, plus the two values we overwrote: its prior
    /// `alphaValue` and its prior `ignoresMouseEvents`.
    ///
    /// L43(c) — THE SAVED VALUES MUST NOT OUTLIVE THE OBJECT THEY BELONG TO. This is the O3
    /// raw-pointer class one round on: a `usize` band address plus two remembered floats is a
    /// restore that, after AppKit rebuilds its fullscreen toolbar window, writes someone else's
    /// alpha into freed memory. `Retained` makes the pair inseparable — the values live exactly as
    /// long as the object does, and `restore_band` is also the only place the retain is released, so
    /// "restored" and "let go" are one edit. `Retained` is not `Send`, so this is a thread-local like
    /// `ADOPTED` and `OBSERVER`; every caller is on the AppKit main thread by construction.
    type BandGuard = (objc2::rc::Retained<objc2::runtime::AnyObject>, f64, bool);
    thread_local! {
        static BAND: std::cell::RefCell<Option<BandGuard>> =
            const { std::cell::RefCell::new(None) };
        /// v0.9.68 fix tail (T2): the hysteresis counter — consecutive passes that positively
        /// identified the band and could not silence it. It is the ONLY number the applier keeps
        /// about the band decision, it is threaded through [`super::mac_band_action`] (which owns
        /// every rule for raising and clearing it) and it is written back unconditionally on every
        /// pass, including the early exits. So it cannot latch: there is no code path that leaves
        /// yesterday's count standing without re-observing the failure today (L43(b)).
        static BAND_MISSES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
        /// v0.9.69 tail (T4, skeptic B's Y-2): did the PREVIOUS pass end with the band neutralized
        /// and at least one light NOT in our content view? That is a window control sealed inside an
        /// invisible click-through window, and the band decision is taken before the button loop, so
        /// only the NEXT pass can act on it. Threaded through the pass and written back on every
        /// exit, exactly like `BAND_MISSES` — one observation, never a memory.
        static ADOPT_INCOMPLETE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// v0.9.68 (§7 P2): is `cand` SHAPED like the fullscreen band, measured against our own window?
    ///
    /// The band is a full-width strip pinned to the top of the fullscreen window: same width, same
    /// left edge, its top at or above ours (it parks OFF-SCREEN above the top edge while un-hovered,
    /// which is why "above" is allowed and why VISIBILITY is deliberately NOT a term — the pass that
    /// matters most is the one that runs before the user has ever hovered), and a height that is a
    /// small fraction of the window's. Four terms, and together they are narrow enough that no panel,
    /// popup or sheet Falcon can produce satisfies them.
    ///
    /// This is the geometric half of "positively identified THIS pass" (L43(a)). The class-name check
    /// is NOT here: §7 makes `NSToolbarFullScreenWindow` confirmation-only, so it is logged by
    /// `identify_band` and gates nothing — a macOS release that renames the class must not silently
    /// turn the primary arm off.
    unsafe fn band_geometry_ok(cand: Id, ours: Id) -> bool {
        let c = msg_rect(cand, sel(c"frame"));
        let o = msg_rect(ours, sel(c"frame"));
        let finite = [c.origin.x, c.origin.y, c.size.w, c.size.h, o.origin.x, o.origin.y, o.size.w, o.size.h]
            .iter()
            .all(|v| v.is_finite());
        if !finite || o.size.w <= 0.0 || o.size.h <= 0.0 || c.size.w <= 0.0 || c.size.h <= 0.0 {
            return false;
        }
        (c.size.w - o.size.w).abs() <= 1.0
            && (c.origin.x - o.origin.x).abs() <= 1.0
            && (c.origin.y + c.size.h) >= (o.origin.y + o.size.h) - 1.0
            && c.size.h < o.size.h * 0.5
    }

    /// v0.9.68 (§7 P2): THE STRUCTURAL IDENTIFICATION CHAIN, in the spec's order. Null = not found
    /// this pass, which is [`super::MacBandState::Absent`] — patience, not failure (fix tail T2).
    ///
    /// ── WHICH CHAIN DOES WHAT (fix tail T2, correcting the v0.9.68 commit's central claim) ──────
    /// The shipped message said chain (1) is the strong link that carries the identification. Half
    /// true, and the wrong half at the deciding moment: **(2)/(3) are the BOOTSTRAP and (1) is the
    /// SUSTAINER**. A fullscreen's first pass has an EMPTY stash — the windowed `Released` arm hands
    /// every button back and `take()`s the entry — so chain (1) has nothing to read until an
    /// adoption has stood for at least one pass. Only from the second pass on is it the strongest
    /// answer available. The `band=` token names the chain that answered, so the field log settles
    /// which one actually carries each phase instead of a comment claiming it.
    ///
    /// (1) THE STASHED TITLEBAR CONTAINER'S WINDOW. `ADOPTED[idx].1` is the superview we took a
    ///     button FROM — `NSTitlebarContainerView` — and the whole mechanism this round is about is
    ///     AppKit re-hosting that container into its fullscreen toolbar window. The (f) validator at
    ///     the hand-back already computes `sup.window` and throws the answer away after comparing it
    ///     to ours; this asks the same question FOR its answer.
    ///     Fix tail T2 (skeptic E's O1): it is geometry-gated LIKE THE OTHERS. "Not ours" alone is
    ///     an unbounded licence — the container can be re-hosted into any window AppKit likes, and
    ///     a strong link to the wrong object is still a write to the wrong window (L43(a) says
    ///     POSITIVELY identified, and a link is only half of that). The gate costs two frame reads.
    /// (2) THE CHILD/PARENT LINK. AppKit attaches the band to the window it belongs to, so a
    ///     `childWindows` entry that is shaped like a band is one. Geometry-gated.
    /// (3) TOP-ANCHORED `NSApp.windows`. The cold-start fallback, and — with (2) — the one that
    ///     carries the FIRST pass of a fullscreen, per the note above. Geometry-gated, and
    ///     additionally refused if the candidate is some other window's child, so a sheet on a
    ///     second window can never be mistaken for our band.
    unsafe fn identify_band(window: Id, stash: &[Option<AdoptedPair>; 3]) -> (Id, &'static str) {
        for entry in stash.iter().flatten() {
            let sup = ptr_of(&entry.sup);
            if sup.is_null() {
                continue;
            }
            let w = msg_id(sup, sel(c"window"));
            if !w.is_null() && w != window && band_geometry_ok(w, window) {
                return (w, "stashed titlebar container");
            }
        }
        let kids = msg_id(window, sel(c"childWindows"));
        if !kids.is_null() {
            let n = msg_usize(kids, sel(c"count"));
            for i in 0..n {
                let w = msg_id_at(kids, sel(c"objectAtIndex:"), i);
                if !w.is_null() && w != window && band_geometry_ok(w, window) {
                    return (w, "childWindows link");
                }
            }
        }
        let cls = objc_getClass(c"NSApplication".as_ptr());
        if !cls.is_null() {
            let app = msg_id(cls, sel(c"sharedApplication"));
            if !app.is_null() {
                let wins = msg_id(app, sel(c"windows"));
                if !wins.is_null() {
                    let n = msg_usize(wins, sel(c"count"));
                    for i in 0..n {
                        let w = msg_id_at(wins, sel(c"objectAtIndex:"), i);
                        if w.is_null() || w == window || !band_geometry_ok(w, window) {
                            continue;
                        }
                        let parent = msg_id(w, sel(c"parentWindow"));
                        if !parent.is_null() && parent != window {
                            continue; // another window's child — never ours to write to
                        }
                        return (w, "NSApp.windows (top-anchored)");
                    }
                }
            }
        }
        (std::ptr::null_mut(), "")
    }

    /// v0.9.68 (§7 P2): neutralize the identified band, and REPORT WHAT THE OBJECT SAYS AFTERWARDS.
    /// `Some((alpha, ignores))` = both writes read back — the caller may keep the primary arm.
    /// `None` = they did not, which is [`super::MacBandState::FoundUnneutralizable`]: a band we
    /// cannot verify is a band that may still be stealing the owner's clicks. Fix tail T2: that is
    /// now sharply DIFFERENT from never finding one — this is the only state that can demote, and
    /// only after it repeats.
    ///
    /// `ignoresMouseEvents` is the LOAD-BEARING write. A zero-alpha `NSWindow` still hit-tests — an
    /// invisible strip over the traffic lights is the owner's report exactly, minus the visual clue —
    /// so alpha alone would have looked fixed in a screenshot and behaved identically under the
    /// cursor. `alphaValue` is cosmetic: it is what makes the strip stop appearing.
    ///
    /// L43(a)/(c), THE CAPTURE RULE: the prior values are read ONCE, when this band object first
    /// becomes ours to hold. Re-reading them on a later pass would read back OUR OWN writes and
    /// remember `alpha 0 / ignores YES` as "what AppKit wanted", making every subsequent restore a
    /// no-op — the exact shape of an irreversible latch. A DIFFERENT band object (AppKit rebuilt the
    /// container) restores the old one first and starts clean; nothing is ever remembered across a
    /// rebuild.
    // ── v1.0 MERGE (MAC_ROUND8_RESULTS §3): THE HOVER FLASH, ANSWERED ON THE EDGE. ──────────
    //
    // THE REPORT (tester round 8, item 1): in green-button fullscreen, hovering the top-left corner
    // flashes the system's strip for a very short moment. Functionally harmless — it vanishes before
    // it can intercept a click, because `ignoresMouseEvents` is the load-bearing write and it is
    // never the one AppKit reverses — and visually annoying.
    //
    // THE DIAGNOSIS, AND THE SILENCE THAT MADE IT: the flash left NO `band identified` line and NO
    // posture transition. Same object, same posture `Held`. So nothing about Falcon's model changed
    // — AppKit's own hover-reveal animation re-raised the alpha of the band we had already zeroed,
    // and the fullscreen poll (`FS_POLL_MS` = 250 ms, "4 re-assertions a second") re-zeroed it on the
    // next pass. A ≤250 ms flash that self-clears while still hovered is exactly what that produces.
    //
    // THE FIX IS THE EDGE, NOT A FASTER CLOCK. Round 8 rejected the faster poll by default (more
    // wakeups, against the energy line, and still a flash) and named the event-driven re-assert as
    // preferred: KVO on the band's `alphaValue` while we hold it, re-zeroed inside the observation.
    // The poll STAYS, unchanged, as the belt — if `alphaValue` turns out not to be KVO-compliant for
    // the way AppKit animates it, or the observer fails to install, the behaviour is exactly what
    // round 8 measured and nothing is worse.
    //
    // RUNTIME-UNPROVEN, and the honesty matters: there is no Mac here. What IS proven is that this
    // compiles for aarch64 and that the arming/disarming is total (`watch` on every neutralize,
    // `unwatch` at the top of every restore, so our own restore write can never be re-zeroed by our
    // own observer). The tester round after this batch is what turns the mechanism into a fact.
    static BAND_KVO_SAID: AtomicBool = AtomicBool::new(false);
    thread_local! {
        /// The KVO observer object, retained for as long as it is registered. Like `OBSERVER`: a
        /// dropped observer is a dangling receiver, and KVO does not hold it for us.
        static BAND_OBS: std::cell::RefCell<Option<objc2::rc::Retained<objc2::runtime::AnyObject>>> =
            const { std::cell::RefCell::new(None) };
        /// The band we are registered ON, as a bare address, or 0. It is ONLY ever compared — never
        /// dereferenced — and it is non-zero exactly while `BAND` holds a `Retained` of that same
        /// object, so the L43(c) lifetime argument the `BandGuard` doc makes covers it too.
        static BAND_KVO: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
        /// Re-entrancy: our own `setAlphaValue:` inside the observation posts the observation again.
        static BAND_KVO_BUSY: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// `observeValueForKeyPath:ofObject:change:context:`. Re-zero, and only when there is something
    /// to re-zero: a write of the value it already holds would still post, and posting from inside a
    /// posting is how a KVO callback becomes a stack overflow.
    extern "C" fn band_alpha_cb(
        _this: *mut objc2::runtime::AnyObject,
        _cmd: objc2::runtime::Sel,
        _key_path: *mut objc2::runtime::AnyObject,
        object: *mut objc2::runtime::AnyObject,
        _change: *mut objc2::runtime::AnyObject,
        _context: *mut c_void,
    ) {
        let run = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            if BAND_KVO_BUSY.with(|b| b.get()) {
                return; // our own write, coming back round
            }
            let watched = BAND_KVO.with(|c| c.get());
            if watched == 0 || watched != object as usize {
                return; // not the band we hold — never write to someone else's window
            }
            unsafe {
                let a = msg_double(object as Id, sel(c"alphaValue"));
                if !a.is_finite() || a <= 0.001 {
                    return; // already where we want it (this includes our own restore's read-backs)
                }
                BAND_KVO_BUSY.with(|b| b.set(true));
                msg_set_double(object as Id, sel(c"setAlphaValue:"), 0.0);
                BAND_KVO_BUSY.with(|b| b.set(false));
                // ONCE per process, not once per hover: this fires on every reveal animation frame
                // AppKit runs, and a per-event line would be the log flood the round-8 report is
                // about, in text. The number in it is the first raise this session actually saw.
                if !BAND_KVO_SAID.swap(true, Ordering::Relaxed) {
                    let poll = super::FS_POLL_MS;
                    log_event(&format!(
                        "titlebar: band alpha re-asserted on the observation edge (AppKit raised it to {a:.2}) — the round-8 hover flash; the {poll} ms poll remains the belt"
                    ));
                }
            }
        }));
        if run.is_err() {
            log_event("titlebar: band alpha observation panicked (recovered)");
        }
    }

    /// Get-or-declare the KVO observer class (idempotent — `observer_class`'s pattern).
    fn band_observer_class() -> Option<&'static objc2::runtime::AnyClass> {
        use objc2::runtime::{AnyClass, AnyObject, NSObject, Sel};
        use objc2::ClassType;
        if let Some(c) = AnyClass::get("FalconBandAlphaObserver") {
            return Some(c);
        }
        let mut b = objc2::declare::ClassBuilder::new("FalconBandAlphaObserver", NSObject::class())?;
        unsafe {
            b.add_method(
                objc2::sel!(observeValueForKeyPath:ofObject:change:context:),
                band_alpha_cb
                    as extern "C" fn(
                        *mut AnyObject,
                        Sel,
                        *mut AnyObject,
                        *mut AnyObject,
                        *mut AnyObject,
                        *mut c_void,
                    ),
            );
        }
        Some(b.register())
    }

    /// Arm the observation on `band`. Idempotent per object; a DIFFERENT object disarms the old one
    /// first, so there is never more than one registration and never one on a band we let go of.
    unsafe fn watch_band_alpha(band: Id) {
        if BAND_KVO.with(|c| c.get()) == band as usize {
            return;
        }
        unwatch_band_alpha();
        let Some(cls) = band_observer_class() else { return };
        unsafe {
            let obs: objc2::rc::Retained<objc2::runtime::AnyObject> = objc2::msg_send_id![cls, new];
            let kp = objc2_foundation::NSString::from_str("alphaValue");
            let _: () = objc2::msg_send![
                band as *mut objc2::runtime::AnyObject,
                addObserver: &*obs,
                forKeyPath: &*kp,
                // No options: the callback re-reads the LIVE value off the object rather than
                // trusting a change dictionary, which is this module's rule everywhere (P5(2)).
                options: 0usize,
                context: std::ptr::null_mut::<c_void>(),
            ];
            BAND_OBS.with(|c| *c.borrow_mut() = Some(obs));
            BAND_KVO.with(|c| c.set(band as usize));
        }
    }

    /// Disarm. Called at the TOP of `restore_band`, before it writes AppKit's prior alpha back —
    /// otherwise our own restore would be observed and immediately re-zeroed, which is the same
    /// irreversible-latch shape L43(a) exists to forbid, arrived at from the other side.
    unsafe fn unwatch_band_alpha() {
        let watched = BAND_KVO.with(|c| c.get());
        if watched == 0 {
            return;
        }
        BAND_KVO.with(|c| c.set(0));
        if let Some(obs) = BAND_OBS.with(|c| c.borrow_mut().take()) {
            unsafe {
                let kp = objc2_foundation::NSString::from_str("alphaValue");
                let _: () = objc2::msg_send![
                    watched as *mut objc2::runtime::AnyObject,
                    removeObserver: &*obs,
                    forKeyPath: &*kp,
                ];
            }
        }
    }

    #[expect(clippy::nonminimal_bool, reason = "Clippy's form of the `fresh` test regroups it; it stays as written")]
    unsafe fn neutralize_band(band: Id, src: &str, guard: &mut Option<BandGuard>) -> Option<(f64, bool)> {
        let fresh = !guard.as_ref().is_some_and(|(b, _, _)| ptr_of(b) == band);
        if fresh {
            // Whatever we held is not this object — give it back, intact. (Its read-back is
            // deliberately dropped: the object we are about to describe is a DIFFERENT band, and
            // the identify line below is what this pass has to say.)
            let _ = restore_band(guard);
            let prior_a = msg_double(band, sel(c"alphaValue"));
            let prior_i = msg_bool(band, sel(c"ignoresMouseEvents"));
            let r = objc2::rc::Retained::retain(band as *mut objc2::runtime::AnyObject)?;
            *guard = Some((r, if prior_a.is_finite() { prior_a } else { 1.0 }, prior_i));
            let note = format!(
                "titlebar: fullscreen band identified via {src} (class {}, prior alpha {prior_a:.2}, prior ignoresMouseEvents {})",
                class_name_of(band),
                u8::from(prior_i),
            );
            let mut last = LAST_BAND_ID.lock().unwrap_or_else(|e| e.into_inner());
            if *last != note {
                *last = note.clone();
                log_event(&note);
            }
        }
        msg_set_bool(band, sel(c"setIgnoresMouseEvents:"), true);
        msg_set_double(band, sel(c"setAlphaValue:"), 0.0);
        // READ BACK — the posture line reports THESE, never the values we wrote (P5(2)).
        let a = msg_double(band, sel(c"alphaValue"));
        let i = msg_bool(band, sel(c"ignoresMouseEvents"));
        let ok = i && a.is_finite() && a <= 0.001;
        // v1.0 MERGE (round-8 §3): arm the alpha observation on the band we are holding — and only
        // on one that actually read back neutralized, since a band we could not silence is one the
        // §6b hysteresis may be about to hand back to AppKit.
        if ok {
            watch_band_alpha(band);
        }
        ok.then_some((a, i))
    }

    /// v0.9.68 (§7 P2, L43(a)/(c)): give the band back exactly as we found it and let go of it.
    /// `None` = we were holding nothing. Every non-`Neutralize` arm of [`super::mac_band_action`]
    /// runs this, which is what makes the restore edges total: the first `Released` pass, `DidExit`
    /// (which reaches the same pass with `os_fullscreen` false), a demotion, and every early exit of
    /// the pass (fix tail T3) — plus a rebuilt band, from `neutralize_band`'s fresh-object branch.
    ///
    /// ── fix tail T5 (skeptic F's O2): IT READS BACK, LIKE THE NEUTRALIZATION DOES ───────────────
    /// §7 P5(2) said "values READ BACK never as-written", and the shipped code honoured that on the
    /// way in and not on the way out: `restore_band` wrote two properties and reported `true` — the
    /// arithmetic of the write, not the state of the object. A restore that silently fails is the
    /// worst residue this round can leave (a band left click-through and invisible after Falcon has
    /// stopped managing it, with the log saying `restored`), so the two values come back off the
    /// object and the caller prints THOSE. `Some((ok, alpha, ignores))`, where `ok` is "both
    /// properties now read as what AppKit had before we touched them".
    ///
    /// ── v0.9.69 TAIL (T3, skeptic A's Y-6): IT LETS GO ONLY WHEN THE BAND ACTUALLY WENT BACK ─────
    /// v0.9.68 `take()`d the guard at the top, unconditionally, so a restore that failed its own
    /// read-back reported the failure and then threw away the only handle that could ever retry it —
    /// a band left invisible and click-through for the life of the process, with the log's word for
    /// it printed once. The read-back is now the gate on letting go: the guard survives a failure,
    /// the P4 poll retries it 250 ms later, and `mac_posture_after_restore` keeps the lights out of
    /// that band in the meantime.
    ///
    /// The one place a failure still loses the handle is `neutralize_band`'s fresh-object branch,
    /// and that is correct rather than tolerated: reaching it means the band object we were holding
    /// is not the one on screen any more (AppKit rebuilt the container), so there is nothing left to
    /// retry — you cannot restore a window that no longer exists. The new object's own priors are
    /// captured clean in the same breath.
    unsafe fn restore_band(guard: &mut Option<BandGuard>) -> Option<(bool, f64, bool)> {
        // v1.0 MERGE (round-8 §3): FIRST, before a single write — see `unwatch_band_alpha`. It is
        // unconditional and it is above the `?`-return on purpose only in spirit: there is nothing
        // to disarm when we hold nothing, and `unwatch_band_alpha` is a no-op in exactly that case.
        unwatch_band_alpha();
        let (b, alpha, ignores) = guard.as_ref()?;
        let (alpha, ignores) = (*alpha, *ignores);
        let id = ptr_of(b);
        msg_set_bool(id, sel(c"setIgnoresMouseEvents:"), ignores);
        msg_set_double(id, sel(c"setAlphaValue:"), alpha);
        // READ BACK. `alpha` is a float we wrote verbatim, so equality is the right test (no
        // arithmetic happened to it); a non-finite read can never equal a finite prior, so a dead
        // object's garbage reads as a failure rather than as success.
        let a = msg_double(id, sel(c"alphaValue"));
        let i = msg_bool(id, sel(c"ignoresMouseEvents"));
        let ok = i == ignores && a == alpha;
        if ok {
            LAST_BAND_ID.lock().unwrap_or_else(|e| e.into_inner()).clear();
            // …and the retain drops HERE, after the values that belong to it were used AND verified.
            *guard = None;
        }
        Some((ok, a, i))
    }

    /// v0.9.68 fix tail (T3, skeptic E's O3): THE ONLY WAY OUT OF A PASS THAT DID NOTHING.
    ///
    /// Every early exit of `apply_posture_inner` used to be a bare `fail_posture(…); return None`,
    /// and the band block runs BEFORE the ones inside the button loop — so a pass that neutralized
    /// the band and then found a null button left AppKit's band click-through and invisible with
    /// nothing of ours hosting the lights, until some later pass happened to reach the restore. That
    /// is the L43(a) "restore edges must be total" rule losing to a `return`. This is the shared
    /// epilogue every exit now takes: give the band back, forget the miss count (a pass that could
    /// not run has observed nothing, so it must not contribute to a demotion), then log and bail.
    ///
    /// The intra-pass write/un-write on those paths is deliberate and invisible: no drawing happens
    /// between the two writes (same call, same runloop turn), and the pass ENDS with AppKit's own
    /// band functional — which is the correct state for a Falcon that just failed to host the lights.
    unsafe fn bail_posture(
        why: &str,
        band_guard: &mut Option<BandGuard>,
        misses: &mut u32,
        adopt_incomplete: &mut bool,
    ) -> Option<PosturePass> {
        if let Some((ok, a, i)) = restore_band(band_guard) {
            if !ok {
                log_event(&format!(
                    "titlebar: band restore FAILED while bailing ({why}) — reads alpha {a:.2}, ignoresMouseEvents {}",
                    u8::from(i),
                ));
            }
        }
        *misses = 0;
        // v0.9.69 tail (T4): a pass that could not run observed no adoption either, so it must not
        // hand the next pass a failure it never saw — the same reasoning as the miss counter above.
        *adopt_incomplete = false;
        fail_posture(why);
        None
    }

    /// Put the three standard window buttons where [`super::mac_cluster_posture`] says they live.
    /// Runs BEFORE `center` (the caller's one entry point enforces the order): `center` converts
    /// through each button's CURRENT superview, so it places a just-adopted cluster correctly with
    /// no change of its own — the v0.9.21/v0.9.59 geometry is untouched by this round.
    ///
    /// Every objc step is nil-checked and the whole pass is a no-op on any surprise; the failure
    /// mode is therefore "v0.9.64's behaviour", never a broken window. Two guards earn their keep:
    ///   * the STALE guard — AppKit may rebuild the theme frame across a fullscreen transition and
    ///     hand back NEW button objects; anything we adopted that is no longer the window's own
    ///     button is an orphan in our content view, and an orphan is a SECOND visible cluster. It
    ///     is removed from its superview the moment we notice.
    ///   * the UNCONDITIONAL un-hide on the released path — whatever happened above, a windowed
    ///     Falcon never leaves the window's current close button hidden.
    ///     And note the benign worst case of a failed hand-back: a button left in the content view is
    ///     at the SAME window-space coordinates `center` puts it at either way (`fullSizeContentView`
    ///     makes the content view span the whole window), so it still looks and works exactly right.
    ///
    /// ── v0.9.67 (b): THE HIDDEN DISCIPLINE ──────────────────────────────────────────────────────
    /// `setHidden:YES` is the one write here that OUTLIVES our ownership of the object, and that is
    /// the whole of symptom S2: AppKit re-hosted our adopted, hidden buttons into its own fullscreen
    /// toolbar window, where nothing of ours ever ran again to un-hide them — so the strip revealed
    /// three invisible buttons. Two rules close it, and both are checked PER PASS against live
    /// parentage rather than against anything we remember:
    ///   * hidden is asserted ONLY while the button's superview is verifiably our content view. If
    ///     it is not (AppKit took it back between passes), the pass un-hides it and lets go.
    ///   * the released path un-hides BEFORE it hands anything back, so the window we may be about
    ///     to lose the object to never receives a hidden button.
    ///
    /// ── v0.9.67 (f): HAND-BACK VALIDATION ───────────────────────────────────────────────────────
    /// The stashed superview is a container AppKit owns and may rebuild. Handing a button to a dead
    /// or foreign container is a button that vanishes. It is re-validated — `sup.window == our
    /// window` — immediately before the hand-back; a failed check leaves the button un-hidden in our
    /// content view (the benign worst case above) and logs the orphan.
    ///
    /// ── v0.9.67 (fix tail, C-Y-4): it RETURNS the composed line instead of logging it ───────────
    /// The observability line is only half the pass. `center` can REFUSE — the v0.9.67 (c) rule,
    /// when AppKit has re-hosted the cluster into another window — and a refusal is invisible in a
    /// line written before it happens. The caller pairs this prefix with `center`'s verdict and
    /// logs the whole thing once (`log_posture_line`), so a refusal AND its later resolution both
    /// print. `None` = the pass bailed early and has already logged its own reason.
    ///
    /// ── v0.9.68 (§7): it also returns the EFFECTIVE posture ──────────────────────────────────────
    /// `center` needs it for the achieved-geometry line, and "effective" is the load-bearing word:
    /// the §6b demotion can turn a `Held` into a `Released` inside this pass, and a geometry line
    /// that reported the REQUESTED posture would name the arm the build did not take.
    pub(super) struct PosturePass {
        pub(super) line: String,
        pub(super) posture: super::MacClusterPosture,
        /// v0.9.69 (§8b): the styleMask answer this pass read, carried out so `center` can ask
        /// `mac_cluster_placement` without a second AppKit round-trip.
        pub(super) os_fullscreen: bool,
    }

    pub(super) fn apply_posture(ns_view: *mut c_void, immersive: bool) -> Option<PosturePass> {
        ADOPTED.with(|adopted| {
            BAND.with(|band| {
                BAND_MISSES.with(|misses| {
                    ADOPT_INCOMPLETE.with(|inc| {
                        let mut m = misses.get();
                        // v0.9.69 tail (T4): the PREVIOUS pass's answer goes in, this pass's comes
                        // out — threaded exactly like the miss counter, and written back on every
                        // exit for the same reason: a fact that is not re-observed cannot latch.
                        let mut incomplete = inc.get();
                        let out = unsafe {
                            apply_posture_inner(
                                ns_view,
                                immersive,
                                &mut adopted.borrow_mut(),
                                &mut band.borrow_mut(),
                                &mut m,
                                &mut incomplete,
                            )
                        };
                        misses.set(m); // written back on EVERY exit of the pass, early ones included
                        inc.set(incomplete);
                        out
                    })
                })
            })
        })
    }

    unsafe fn apply_posture_inner(
        ns_view: *mut c_void,
        immersive: bool,
        stash: &mut [Option<AdoptedPair>; 3],
        band_guard: &mut Option<BandGuard>,
        misses: &mut u32,
        adopt_incomplete: &mut bool,
    ) -> Option<PosturePass> {
        // Explicit despite the `unsafe fn` — `unsafe_op_in_unsafe_fn` becomes the default in a later
        // edition, and this block is every objc message in the pass.
        unsafe {
            // T3: every one of these goes home through `bail_posture` — see its doc.
            if ns_view.is_null() {
                return bail_posture("posture: ns_view null", band_guard, misses, adopt_incomplete);
            }
            let window = msg_id(ns_view, sel(c"window"));
            if window.is_null() {
                return bail_posture("posture: no window", band_guard, misses, adopt_incomplete);
            }
            let content = msg_id(window, sel(c"contentView"));
            if content.is_null() {
                return bail_posture("posture: no contentView", band_guard, misses, adopt_incomplete);
            }
            // NSWindowStyleMaskFullScreen = 1 << 14. Read LIVE, every pass — see the L43 note on
            // `mac_cluster_posture`: this is the OS's own answer, not a memory of how we got here,
            // so the green button, F, ⌃⌘F and Mission Control all demote through the same line.
            const NS_WINDOW_STYLE_MASK_FULLSCREEN: usize = 1 << 14;
            let mask = msg_usize(window, sel(c"styleMask"));
            let os_fs = mask & NS_WINDOW_STYLE_MASK_FULLSCREEN != 0;
            let posture_req = super::mac_cluster_posture(os_fs, immersive);

            // ── v0.9.68 (§7 P2/P3): THE BAND, AND THE ARM THIS PASS TAKES ────────────────────────
            // "If I found the band, would I neutralize it?" — asked of the pure fn rather than
            // re-stated here in the applier's own words, so there is exactly ONE place that knows
            // when the primary applies and the objc arm cannot drift away from the tabled decision.
            let look = super::mac_band_action(
                os_fs,
                posture_req,
                super::MacBandState::Neutralized,
                0,
            )
            .0
            .keeps_band();
            // …and now the truth, as the TRI-STATE (fix tail T2). `Absent` is not a failure: it is
            // what every fullscreen's first pass sees, because AppKit builds the band lazily.
            let (state, src) = if !look {
                (super::MacBandState::Absent, "")
            } else {
                let (band, src) = identify_band(window, stash);
                if band.is_null() {
                    (super::MacBandState::Absent, "")
                } else if neutralize_band(band, src, band_guard).is_some() {
                    (super::MacBandState::Neutralized, src)
                } else {
                    (super::MacBandState::FoundUnneutralizable, src)
                }
            };
            // ── v0.9.69 TAIL (T4): AND WHAT THE LAST PASS LEFT BEHIND ────────────────────────────
            // A band this pass just neutralized is fine; a band the LAST pass neutralized and then
            // failed to empty is a light sealed inside an invisible click-through window, and only
            // this pass can say so. `mac_band_state_carry` folds that into the tri-state so the
            // v0.9.68 hysteresis escalates it — no second counter, no second policy.
            let observed = state;
            let state = super::mac_band_state_carry(observed, *adopt_incomplete);
            // v0.9.69 TAIL-2 (U1): the FACT, not a re-derivation of it. The token below used to ask
            // `src.is_empty()`, reasoning that a carried escalation has no identification chain of
            // its own — but `observed == Neutralized` is the carry's own precondition, and a band
            // that read back as neutralized was necessarily IDENTIFIED, so `src` is never empty on a
            // carry pass. The arm could not fire, and the pass printed `unneutralizable(via
            // childWindows link, …)` instead: an identification claim invented for an escalation
            // that came from somewhere else entirely. The state an arm describes has to be the state
            // that triggers it.
            let carried = state != observed;
            let (action, next_misses) =
                super::mac_band_action(os_fs, posture_req, state, *misses);
            *misses = next_misses;
            // Every arm but the primary gives AppKit its band back — the L43(a) restore edge, which
            // therefore covers Released, DidExit (same pass, os_fs false), the demotion, a band that
            // has gone away, and a failed neutralization we are still being patient about.
            let restored = if action.keeps_band() { None } else { restore_band(band_guard) };
            // THE DEMOTION (§6b fallback): the cluster goes back to AppKit even though the OS says
            // fullscreen, so AppKit's own band hosts the real window controls the stock way. Note
            // the ORDER — the band has just been restored above, so the container the buttons are
            // about to be handed back into is functional stock chrome by the time they arrive.
            let posture_arm =
                if action.demotes() { super::MacClusterPosture::Released } else { posture_req };
            // ── v0.9.69 TAIL (T3): …UNLESS THE BAND REFUSED TO COME BACK ─────────────────────────
            // `restore_band` now reports failure AND keeps its retain, so this pass can decline to
            // hand the only window controls into a window it could not un-silence, and the next
            // 250 ms pass retries. See `mac_posture_after_restore`.
            let restore_failed = matches!(restored, Some((false, _, _)));
            let posture = super::mac_posture_after_restore(os_fs, posture_arm, restore_failed);
            let restore_hold = posture != posture_arm;
            // ── THE `band=` TOKEN (fix tail T5): state, then what the restore actually did ───────
            // The state word names the arm AND the identification chain that answered — which is
            // the R1 question ("(2)/(3) bootstrap, (1) sustains") answerable straight from a field
            // log. The old `neutralized(a=0.00,i=1)` carried no information by construction: those
            // two values are what `neutralize_band`'s read-back GATE demands before it will report
            // success, so they could never read as anything else. The read-back sourcing that
            // matters is still here — reaching this word at all means both properties were read
            // back off the object — and the priors, which do vary, are on the identify line.
            // ── v0.9.69 TAIL (T5b): `stock` — THE WORD FOR "WE DID NOT LOOK, ON PURPOSE" ─────────
            // `MacBandState` is deliberately a TRI-state and stays one: for the DECISION, a band we
            // never went looking for and a band that is not there yet are the same instruction. For
            // the LOG they are opposites. `absent` on an immersive pass reads as "AppKit has not
            // built its band yet", i.e. a state we are waiting out — when in fact §8b's immersive
            // arm is the design working perfectly and we are deliberately not touching the strip.
            // Worse, the first such pass printed `absent,restored`, which says in one breath that
            // there was no band and that we gave one back.
            //
            // So the token asks `look`, which is the applier's own word for "did the tabled decision
            // send me to find it": `stock` = the band is AppKit's and we left it that way (every
            // windowed pass, and every immersive one); `absent` keeps its original and now truthful
            // meaning — we looked and there was nothing there yet. The tri-state is untouched.
            let mut band_tok = match state {
                super::MacBandState::Absent if !look => "stock".to_string(),
                super::MacBandState::Absent => "absent".to_string(),
                super::MacBandState::Neutralized => format!("neutralized(via {src})"),
                super::MacBandState::FoundUnneutralizable if carried => {
                    // T4's carry (U1): this pass silenced the band perfectly well — what failed was
                    // the LAST pass's adoption, so the light is sealed inside a band that is working
                    // exactly as asked. Naming a chain here would credit the wrong mechanism.
                    format!("neutralized-but-not-emptied(via {src}, miss {next_misses}/{})", super::MAC_BAND_DEMOTE_AFTER)
                }
                super::MacBandState::FoundUnneutralizable => {
                    format!("unneutralizable(via {src}, miss {next_misses}/{})", super::MAC_BAND_DEMOTE_AFTER)
                }
            };
            match restored {
                Some((true, _, _)) => band_tok.push_str(",restored"),
                Some((false, a, i)) => {
                    band_tok.push_str(&format!(",restore-failed(a={a:.2},i={})", u8::from(i)));
                }
                None => {} // we were holding nothing — nothing to give back, nothing to claim
            }
            if restore_hold {
                // T3: say that the lights were KEPT rather than handed into a band we still hold.
                band_tok.push_str(",HELD-BACK(lights kept in our view until the restore lands)");
            }

            // v0.9.67 (e): what the observability line reports, filled in as the loop runs. Per
            // button: is its superview OURS — the fact that tells "did not run" apart from "was
            // undone", and that nothing in the log could answer before. (v0.9.69: the companion
            // `hidden` array is gone; see `fmt_btn`. It is also the ORPHAN detector below, so it
            // stays a live read after the loop's work rather than a record of what we asked for.)
            let mut owned = [false; 3];
            // fix tail T5: which buttons this pass TRIED to hand back, and why one could not be —
            // both halves of the demoted line's suffix are computed from live reads after the loop
            // (`had_stash && !owned` = it went home), never from "we called addSubview:".
            let mut had_stash = [false; 3];
            let mut refusal: Option<&'static str> = None;
            // v0.9.69 TAIL (T2, the belt): containers that received a button home this pass, so the
            // relayout ask below is made once per container instead of once per button.
            // TAIL-2 (U5): held as `Retained`, not as a raw `Id`. The only strong reference we had to
            // the container was `adopted`, and it is dropped at the end of its own `if let` — so the
            // belt was messaging a pointer nothing of ours kept alive. Safe today (the `attached`
            // check two lines earlier proves a live superview or window), but it inverts this
            // module's own v0.9.67 O3 discipline: "our own retain is what makes these sends safe",
            // and safety that rests on a proof rather than a retain is the class that rots.
            let mut relayout: [Option<objc2::rc::Retained<objc2::runtime::AnyObject>>; 3] =
                [None, None, None];

            for (idx, name) in [(0usize, "close"), (1, "miniaturize"), (2, "zoom")] {
                let btn = msg_id_at(window, sel(c"standardWindowButton:"), idx);
                if btn.is_null() {
                    // native controls off / borderless — nothing to move (T3: via the epilogue)
                    return bail_posture(name, band_guard, misses, adopt_incomplete);
                }
                // STALE guard (see above): drop an orphan from a rebuilt theme frame. v0.9.67 (b):
                // un-hide it on the way out — we are about to stop being able to reach it, and a
                // hidden dangling button is exactly the state this round exists to make impossible.
                // v0.9.67 (fix tail, O3): and it is REACHABLE — our own retain is what makes these
                // two messages safe to send to an object AppKit may already have let go of.
                let stale = stash[idx].as_ref().is_some_and(|a| ptr_of(&a.btn) != btn);
                if stale {
                    if let Some(a) = stash[idx].take() {
                        msg_set_bool(ptr_of(&a.btn), sel(c"setHidden:"), false);
                        msg_void(ptr_of(&a.btn), sel(c"removeFromSuperview"));
                    }
                }
                if posture.holds() {
                    let sup = msg_id(btn, sel(c"superview"));
                    if sup != content {
                        if sup.is_null() {
                            return bail_posture("posture: no superview", band_guard, misses, adopt_incomplete);
                        }
                        // Record the ORIGINAL parent exactly once — a re-entry must never overwrite
                        // it with our own content view, or the hand-back has nowhere to go.
                        // v0.9.69 TAIL (T2): …and the ORIGINAL FRAME with it, read HERE, which is
                        // the last instant it is still AppKit's own: `apply_mac_window_chrome` runs
                        // this pass before `center`, and `center` is the only thing in Falcon that
                        // ever writes a button's origin. Read before the `addSubview:` below for the
                        // same reason the parent is — after the re-parent the number would be in a
                        // different view's coordinate space.
                        if stash[idx].is_none() {
                            let home = msg_rect(btn, sel(c"frame"));
                            stash[idx] = retain_pair(btn, sup, home);
                        }
                        msg_set_id(content, sel(c"addSubview:"), btn);
                    }
                    // v0.9.67 (b) asked, after re-reading the parent, whether to HIDE this button.
                    // v0.9.69 (§8b) deletes the question: `Held` is the only holding posture left
                    // and it is the chrome-UP one, so a cluster of ours is a cluster the user can
                    // see. `setHidden:NO` is asserted rather than assumed — this pass may be the one
                    // that inherits a button v0.9.68 hid, and the un-hide must not wait for a
                    // Released pass to arrive. The parent is still re-read for the LINE (`ours`),
                    // which is the fact that told "did not run" apart from "was undone".
                    let mine = msg_id(btn, sel(c"superview")) == content;
                    msg_set_bool(btn, sel(c"setHidden:"), false);
                    owned[idx] = mine;
                } else {
                    // RELEASED — every demotion edge lands here.
                    // v0.9.67 (b): UN-HIDE FIRST. Whatever happens below, including a hand-back
                    // that moves this object out of our reach, it leaves visible.
                    msg_set_bool(btn, sel(c"setHidden:"), false);
                    // v0.9.67 (fix tail, O3): `take()` — the hand-back is also where our two retains
                    // are released, so an adoption holds them for exactly as long as it stands.
                    if let Some(adopted) = stash[idx].take() {
                        if ptr_of(&adopted.btn) == btn {
                            had_stash[idx] = true;
                            let sup = ptr_of(&adopted.sup);
                            let sup_win = if sup.is_null() {
                                std::ptr::null_mut()
                            } else {
                                msg_id(sup, sel(c"window"))
                            };
                            // ── fix tail T1 (skeptic E's R2+R3): THE HAND-BACK IS TWO RULES ─────
                            // v0.9.67 (f) refuses to hand a button to a container that is not in
                            // OUR window, and windowed that is exactly right: there, a container
                            // in another window is a rebuilt-theme-frame artefact and handing a
                            // button to it is how a close button disappears.
                            //
                            // In FULLSCREEN it is exactly wrong, and that is R2. During fullscreen
                            // AppKit re-hosts `NSTitlebarContainerView` into its own toolbar/band
                            // window — the container in the foreign window IS the stock home, and
                            // it is the only place from which "let the system band host the
                            // lights" (the owner's §6b fallback) can possibly be true. Refusing it
                            // left the buttons stranded in our content view with the band restored
                            // to full function: the ORIGINAL bug, reproduced BY the fallback, with
                            // the stash emptied so nothing could ever put them back. It also left
                            // a second, live cluster on screen (R3) which the STALE guard could
                            // never collect, because collection needs the button to still be ours.
                            //
                            // So: fullscreen hands back into the stashed container whatever window
                            // it now lives in, and only asks that the container still be ATTACHED
                            // to something — a container in no window and no superview is detached
                            // (the `Retained` stash is what makes that question safe to ask at
                            // all: the object is alive to answer it), and handing a button into
                            // one is how it vanishes. That single case falls back to the v0.9.67
                            // orphan arm, and the line says which happened.
                            let attached = !sup.is_null()
                                && (!sup_win.is_null()
                                    || !msg_id(sup, sel(c"superview")).is_null());
                            let sup_ok = if os_fs { attached } else { sup_win == window };
                            if sup_ok {
                                if msg_id(btn, sel(c"superview")) == content {
                                    msg_set_id(sup, sel(c"addSubview:"), btn);
                                }
                                // ── v0.9.69 TAIL (T2): GIVE IT BACK ITS OWN GEOMETRY TOO ───────
                                // `addSubview:` preserves the frame, and the frame this button is
                                // wearing is the one `center` wrote to sit it in Falcon's 44 pt
                                // bar. Handed into AppKit's own container that is simply wrong
                                // furniture in someone else's room — and §8b's immersive arm is
                                // the state `mac_cluster_placement` deliberately skips, so no
                                // later pass of ours will correct it either.
                                //
                                // Unconditional, not gated on "did we re-parent this pass": the
                                // button may already have been in `sup` (AppKit re-hosted it back
                                // between passes) and still be carrying our origin. Restoring a
                                // frame that is already correct is a no-op write of identical
                                // numbers, which is the cheaper half of that trade.
                                //
                                // This is BOTH hand-back arms. §8b-immersive and the §6b demotion
                                // are one code path — the demotion reaches here by having turned
                                // `posture` into `Released` above — so there is one restore, not
                                // a pair that could drift.
                                // ── TAIL-2 (U4): ONLY IF IT IS ACTUALLY IN THERE ───────────────
                                // The `addSubview:` above is itself conditional (it fires only when
                                // the button is still ours to move), and AppKit may have re-hosted
                                // the button into a container that is NOT the stashed one. Writing
                                // `home_frame` then means writing a rect measured in one view's
                                // coordinate space into a different view's, and asking the wrong
                                // container to re-lay itself. Same guard as the re-parent, re-read
                                // rather than assumed — this is the pass's last word on parentage.
                                if msg_id(btn, sel(c"superview")) == sup {
                                    msg_set_rect(btn, sel(c"setFrame:"), adopted.home_frame);
                                    relayout[idx] =
                                        objc2::rc::Retained::retain(sup as *mut objc2::runtime::AnyObject);
                                }
                            } else {
                                refusal = Some(if os_fs {
                                    "stashed container is detached (no window, no superview)"
                                } else {
                                    "stashed container is no longer in our window"
                                });
                            }
                        }
                    }
                    owned[idx] = msg_id(btn, sel(c"superview")) == content;
                }
            }
            // ── v0.9.69 TAIL (T2, THE BELT — and it is only a belt) ──────────────────────────────
            // The frame restore above IS the fix: it is the number that was wrong, and putting it
            // back is complete on its own terms. This asks the container to re-lay itself as well,
            // because the honest limit of the restore is that it hands back the geometry AppKit had
            // at ADOPTION time, and the strip a fullscreen band draws may want a different one (a
            // notch, a display change, a different band height). `setNeedsLayout:` is a plain
            // `NSView` message reachable from the shims this module already declares — no new
            // binding surface, no new crate — and it is a REQUEST, not a synchronous re-entry: it
            // marks the container dirty and AppKit lays out on its own next pass, so nothing here
            // runs inside a layout we started. If AppKit does not lay these buttons out (they are
            // frame-positioned, not constraint-driven, on every macOS this has been read against)
            // the message is a no-op and the restore is what carries the fix. That is why this is
            // written as the belt and not as the mechanism.
            for i in 0..3 {
                let Some(handle) = relayout[i].as_ref() else { continue };
                let sup = ptr_of(handle);
                if relayout[..i].iter().flatten().any(|h| ptr_of(h) == sup) {
                    continue; // the same container a previous button already asked
                }
                msg_set_bool(sup, sel(c"setNeedsLayout:"), true);
            }
            // ── v0.9.69 TAIL (T4 / TAIL-2 U2): WHAT THIS PASS HANDS THE NEXT ONE ────────────────
            // "We were meant to be holding the cluster, and at least one button is not in our
            // content view." Both halves are LIVE reads taken after the loop's work — `posture` is
            // the EFFECTIVE posture and `owned` was re-read off each button — so this is an
            // observation, never an intention. It is written on every exit (the bails clear it in
            // `bail_posture`), so a pass that does not re-observe the failure cannot pass it on.
            //
            // TAIL-2 (U2): it deliberately says NOTHING about the band. The shipped tail also asked
            // `action.keeps_band()`, which cleared the carry on the very pass its own escalation had
            // just caused — 0 → 1 → 0 → 1 for ever, and the §6b demotion unreachable. Producing on
            // observation and consuming on danger (`mac_band_state_carry`) is what makes the
            // escalation monotonic; see that fn and the sequence row that pins it.
            *adopt_incomplete = super::mac_adoption_carry(posture, owned.iter().all(|&o| o));
            LAST_FAIL_POSTURE.lock().unwrap_or_else(|e| e.into_inner()).clear();
            // ── v0.9.67 (e): ONE change-only line per posture pass ───────────────────────────────
            // v0.9.65 logged the posture TAG alone, so a pass that ran and was then undone by
            // AppKit looked identical to a pass that never ran, and the objc arm — the only part
            // the 20 pure assertions cannot reach — was otherwise silent. This line carries the
            // styleMask fullscreen bit, both flag inputs, the resolved posture, and per button
            // whether its superview is ours and whether it is hidden. Change-only on the WHOLE
            // composed string (not just the tag), so a live-resize storm inside fullscreen stays
            // silent while a re-parent underneath us prints immediately.
            //
            // ── v0.9.68 (§7 P5(2)) + fix tail T5: …AND THE `band=` TOKEN, WHICH NAMES THE ARM ────
            // `absent` (AppKit has not built it — or we never looked), `neutralized(via <chain>)`
            // (the PRIMARY: identified by that chain and both writes READ BACK off the object),
            // `unneutralizable(via <chain>, miss n/2)` (found and not silenced — the §6b fallback's
            // precondition, counting toward the demotion), each optionally followed by `,restored`
            // or `,restore-failed(a=,i=)` when this pass gave a held band back.
            //
            // ── THE ORPHAN SUFFIX IS DERIVED LIVE (fix tail T5, skeptic E's Y1) ──────────────────
            // It used to be set by the branch that REFUSED a hand-back — a one-shot: the stash entry
            // is `take()`n on that same pass, so the next pass had nothing to refuse and the suffix
            // vanished while the orphaned button was still sitting in our content view, exactly the
            // state it exists to report. An orphan is not an event, it is a CONDITION, and the
            // condition is readable: on a released pass, any button whose superview is still ours is
            // a light in the wrong place. `owned` is re-read off each button after the loop's work,
            // so this is the live check and it persists for as long as the orphan does.
            let orphans = if posture.holds() { 0 } else { owned.iter().filter(|&&o| o).count() };
            // …and the mirror image: a button we were holding that is no longer ours WENT HOME.
            let handed_home = (0..3).filter(|&i| had_stash[i] && !owned[i]).count();
            // ── v0.9.69 (§8b): the released-in-fullscreen suffix, and WHOSE arm it is ─────────────
            // Fullscreen-Released has two causes now and the log must not confuse them, because one
            // is the design working and the other is the owner's explicitly-second-best fallback:
            // TRUE IMMERSIVE hands the lights to the stock strip on purpose (`action.demotes()` is
            // false — nothing failed), while the §6b demotion is a band we identified and could not
            // silence. Same destination, opposite meanings; the leading word says which.
            //
            // `DEMOTED` is kept VERBATIM for the demotion — it is the token §7d told the tester and
            // the architect to grep for, and a round that renames the word it asked people to search
            // for has quietly deleted the evidence trail. The new arm gets its own word instead.
            let released_arm = if action.demotes() {
                "DEMOTED (§6b fallback"
            } else {
                "RELEASED TO THE STOCK STRIP (§8b immersive"
            };
            Some(PosturePass {
                line: format!(
                    "titlebar: posture fs={} immersive={} → {}{} [close {}, miniaturize {}, zoom {}] band={}{}",
                    u8::from(os_fs),
                    u8::from(immersive),
                    posture.tag(),
                    // fix tail T5 (skeptic E's Y1): the suffix says what the buttons ACTUALLY did,
                    // not what the arm was supposed to achieve. T1 makes "handed back" the normal
                    // answer; the other two are the honest residues.
                    if os_fs && !posture.holds() {
                        match (handed_home, orphans) {
                            (0, 0) => format!(" {released_arm} — nothing of ours was adopted; AppKit's band hosts the lights)"),
                            (n, 0) => format!(" {released_arm} — {n} light(s) handed back into AppKit's band container)"),
                            (0, _) => format!(" {released_arm} — hand-back REFUSED, the lights are stranded in our content view)"),
                            (n, _) => format!(" {released_arm} — {n} light(s) handed back, the rest stranded in our content view)"),
                        }
                    } else {
                        String::new()
                    },
                    fmt_btn(owned[0]),
                    fmt_btn(owned[1]),
                    fmt_btn(owned[2]),
                    band_tok,
                    match (orphans, refusal) {
                        (0, _) => String::new(),
                        (n, Some(why)) => format!(" ORPHAN: {n} light(s) left in our content view — {why}"),
                        (n, None) => format!(" ORPHAN: {n} light(s) left in our content view"),
                    },
                ),
                posture,
                os_fullscreen: os_fs,
            })
        }
    }

    /// v0.9.67 (fix tail, C-Y-4): the pass's ONE line, logged once both halves have run.
    ///
    /// `center=refused` is the half that was missing. `center` can decline to move anything — the
    /// v0.9.67 (c) rule, when any of the three buttons reports a window that is not ours, which is
    /// precisely the state the round is about — and a posture line written before it ran said
    /// nothing either way. Worse, the failure it does log is CHANGE-ONLY and per-reason, so a
    /// refusal that persists prints once and its later RESOLUTION prints nothing at all. Carrying
    /// the verdict in the composed line fixes both ends: the token changes, so the line changes, so
    /// it prints — on the refusal and on the recovery. Every FAILED placing exit counts as
    /// `refused`; which one it was is on the companion `titlebar: reposition failed (…)` line.
    /// (v0.9.69 tail T5a: "every non-placing exit" was the wording, and it stopped being true the
    /// moment a pass could decline to place ON PURPOSE. That case is `not-ours`, below.)
    ///
    /// ── v0.9.69 TAIL (T5a): THE THIRD TOKEN ─────────────────────────────────────────────────────
    /// `center` returned a `bool`, and §8b gave `true` a second meaning: "placed the cluster" and
    /// "deliberately placed nothing, because the cluster has gone home to AppKit's band" both printed
    /// `center=ok`. A field reader cannot tell a working immersive fullscreen from a chrome-up one
    /// that way, and `ok` for a pass that touched nothing is the kind of sentence this round exists
    /// to stop writing. Three outcomes, three words.
    #[derive(Clone, Copy, PartialEq, Eq)]
    pub(super) enum CenterVerdict {
        /// The three buttons were read, measured and written. `center=ok`.
        Placed,
        /// The cluster is not ours to lay out this pass (fullscreen + released — see
        /// `mac_cluster_placement`). Nothing was touched and nothing should have been.
        NotOurs,
        /// A placing pass that could not place: a nil button, an unusable frame, or the v0.9.67 (c)
        /// foreign-window refusal. The companion `titlebar: reposition failed (…)` line names which.
        Refused,
    }

    impl CenterVerdict {
        fn tag(self) -> &'static str {
            match self {
                Self::Placed => "ok",
                Self::NotOurs => "not-ours",
                Self::Refused => "refused",
            }
        }
    }

    /// The last pass's verdict, kept for the launch check (`super::mac_window_buttons_verdict`). Every pass writes
    /// it, from both entry points, so it is what the buttons were last told, never a memory of an earlier state.
    static LAST_CENTER: Mutex<Option<CenterVerdict>> = Mutex::new(None);
    pub(super) fn remember_center(verdict: CenterVerdict) {
        *LAST_CENTER.lock().unwrap_or_else(|e| e.into_inner()) = Some(verdict);
    }
    pub(super) fn last_center() -> Option<&'static str> {
        LAST_CENTER.lock().unwrap_or_else(|e| e.into_inner()).map(CenterVerdict::tag)
    }

    pub(super) fn log_posture_line(prefix: Option<String>, verdict: CenterVerdict) {
        let Some(prefix) = prefix else { return }; // the pass bailed and logged its own reason
        let line = format!("{prefix} center={}", verdict.tag());
        let mut last = LAST_POSTURE.lock().unwrap_or_else(|e| e.into_inner());
        if *last != line {
            *last = line.clone();
            log_event(&line);
        }
    }

    /// Reposition the three standard buttons. Every objc step nil-checked (never crashes); the
    /// geometry maths live in the platform-neutral pure fns (`traffic_light_*`, unit-tested).
    ///
    /// v0.9.59 (S3): TWO passes. The first READS all three frames (AppKit's own spacing is data, not
    /// something to re-derive) and the second writes them back with the vertical centering plus ONE
    /// shared horizontal delta (`traffic_light_dx`, clamped inside `leading_inset`). The boot line
    /// reports the delta and — L30 — the left inset READ BACK off the close button afterwards, so a
    /// clamped-to-zero or AppKit-overridden move can never read as a success in the field log.
    ///
    /// ── v0.9.67 (c): THE COORDINATE SOURCE, AND THE REFUSAL ─────────────────────────────────────
    /// `win_h` is read from OUR window and the y is then converted through the button's CURRENT
    /// superview with `fromView:nil` — and `nil` means "the receiver's OWN window's base coords".
    /// Those are the same window only while the buttons are still in our window. Once AppKit has
    /// re-hosted `NSTitlebarContainerView` into its fullscreen toolbar window — the H1 mechanism
    /// this round is built around — they are two different windows with two different heights, and
    /// the write lands the cluster roughly a thousand points above the strip. v0.9.64's "harmless
    /// frame-set in native fullscreen" comment was simply wrong about this.
    ///
    /// The rule now: every button's own `window` must BE our window. If any of the three is foreign,
    /// this pass REFUSES — it moves nothing and logs the refusal (change-only) — rather than writing
    /// a frame derived from the wrong geometry. Refusing is safe by construction: a foreign-hosted
    /// cluster is AppKit's to lay out, the posture pass is what brings it back, and the very next
    /// pass after that re-places it correctly. One window for all three is not an assumption but a
    /// checked fact; the shared-`dx` maths below depends on the three sharing a coordinate space.
    ///
    /// v0.9.67 (fix tail, C-Y-4): it REPORTS — and since the v0.9.69 tail it reports THREE outcomes,
    /// not two. [`CenterVerdict::Placed`] = the three buttons were read, measured and written;
    /// [`CenterVerdict::Refused`] = a placing pass that could not place, for whichever reason its own
    /// change-only line names; [`CenterVerdict::NotOurs`] = the cluster has gone home to AppKit's
    /// fullscreen band and laying it out is not ours to do. The caller folds that into the posture
    /// line as `center=ok|refused|not-ours` — see [`log_posture_line`].
    ///
    /// ── v0.9.68 (§7 P1): THE BAR'S TOP IS THE CONTENT VIEW'S TOP, NOT THE WINDOW FRAME'S ────────
    /// `win_h` was `window.frame.size.height`, and every line of the geometry beneath it assumed the
    /// two agree. Windowed they do — `fullSizeContentView` makes the content view span the whole
    /// window — and that is a fact this build now PROVES on every pass instead of asserting it in a
    /// comment. In fullscreen it is an assumption AppKit never promised: the window frame is the
    /// screen, and where the content view's top edge sits inside it is AppKit's business. That gap is
    /// the tester's report — "the lights are slightly differently placed than in a normal window" —
    /// and the fix is simply to ask the view that actually holds the bar.
    ///
    /// The conversion is `convertRect:toView:nil` on the content view's own `bounds`. Window base
    /// coordinates are always y-up whatever the view's flippedness, so the top edge is
    /// `origin.y + size.h` with no `isFlipped` branch of ours to invert (contrast
    /// `traffic_light_origin_y`, which converts a bare point and therefore must carry the branch).
    /// An unusable read falls back to `win_h` — v0.9.67's behaviour exactly — and the geometry line
    /// says so, because a silent fallback would be indistinguishable from parity.
    ///
    /// ── v0.9.69 (§8b): AND THE PASSES THAT ARE NOT OURS TO PLACE ─────────────────────────────────
    /// `pass` is `(os_fullscreen, effective posture)` from the posture pass, or `None` when that
    /// pass bailed before it could read either (then this behaves exactly as v0.9.68 did). It goes
    /// straight to [`super::mac_cluster_placement`], and a `false` there is [`CenterVerdict::NotOurs`]
    /// — its own word, NOT `Placed`. v0.9.69's first cut returned `true` there, which would have
    /// printed `center=ok` for the whole of an immersive fullscreen in which this fn deliberately
    /// touched nothing; returning `false` would have printed `center=refused` for the same working
    /// state. Neither is true, so the tail gave it the third token (T5a).
    #[expect(clippy::ptr_eq, reason = "the comparison sits inside the unsafe AppKit block; it stays as written")]
    pub(super) fn center(
        ns_view: *mut c_void,
        pass: Option<(bool, super::MacClusterPosture)>,
        bar_h: f64,
        leading_inset: f64,
    ) -> CenterVerdict {
        unsafe {
            // v0.9.69 (§8b): the cluster is AppKit's own, in AppKit's own band window. Its layout is
            // not ours, there is no Falcon bar on screen to centre it in, and asking would trip the
            // v0.9.67 (c) foreign-window refusal on every pass for the life of the fullscreen.
            if let Some((os_fs, p)) = pass {
                if !super::mac_cluster_placement(os_fs, p) {
                    LAST_FAIL_CENTER.lock().unwrap_or_else(|e| e.into_inner()).clear();
                    return CenterVerdict::NotOurs;
                }
            }
            let posture = pass.map(|(_, p)| p);
            if ns_view.is_null() {
                fail("ns_view null");
                return CenterVerdict::Refused;
            }
            let window = msg_id(ns_view, sel(c"window"));
            if window.is_null() {
                fail("no window");
                return CenterVerdict::Refused;
            }
            let win_h = msg_rect(window, sel(c"frame")).size.h;
            if !(win_h.is_finite() && win_h > 0.0) {
                fail("window frame");
                return CenterVerdict::Refused;
            }
            // ── v0.9.68 (P1): the content view's top edge in WINDOW BASE coordinates ──
            let content = msg_id(window, sel(c"contentView"));
            let mut content_top = win_h; // the v0.9.67 source, kept as the honest fallback
            let mut content_read = false;
            if !content.is_null() {
                let b = msg_rect(content, sel(c"bounds"));
                let r = msg_rect_to_view(
                    content,
                    sel(c"convertRect:toView:"),
                    b,
                    std::ptr::null_mut(),
                );
                let top = r.origin.y + r.size.h;
                if top.is_finite() && top > 0.0 {
                    content_top = top;
                    content_read = true;
                }
            }
            // P5(5): the `ns_view == contentView` assumption, asked once and answered in the log.
            if !NS_VIEW_CHECKED.swap(true, Ordering::Relaxed) {
                log_event(&format!(
                    "titlebar: ns_view {} the window's contentView (ns_view {}, contentView {})",
                    if ns_view as Id == content { "IS" } else { "is NOT" },
                    class_name_of(ns_view as Id),
                    class_name_of(content),
                ));
            }
            // ── pass 1: read the cluster (NSWindowCloseButton = 0, Miniaturize = 1, Zoom = 2) ──
            let mut btns: [(Id, Id, CGRect); 3] =
                [(std::ptr::null_mut(), std::ptr::null_mut(), CGRect {
                    origin: CGPoint { x: 0.0, y: 0.0 },
                    size: CGSize { w: 0.0, h: 0.0 },
                }); 3];
            let mut cluster_right = f64::NEG_INFINITY;
            for (idx, name) in [(0usize, "close"), (1, "miniaturize"), (2, "zoom")] {
                let btn = msg_id_at(window, sel(c"standardWindowButton:"), idx);
                if btn.is_null() {
                    fail(name); // native controls off / borderless — nothing to move
                    return CenterVerdict::Refused;
                }
                // v0.9.67 (c): the refusal. `win_h` above and the `fromView:nil` conversion below
                // are only the same coordinate space while this button lives in this window.
                let btn_win = msg_id(btn, sel(c"window"));
                if btn_win != window {
                    fail("foreign window (cluster re-hosted by AppKit — nothing moved)");
                    return CenterVerdict::Refused;
                }
                let sup = msg_id(btn, sel(c"superview"));
                if sup.is_null() {
                    fail("superview");
                    return CenterVerdict::Refused;
                }
                let fr = msg_rect(btn, sel(c"frame"));
                if !(fr.size.h.is_finite() && fr.size.h > 0.0) {
                    fail("button frame");
                    return CenterVerdict::Refused;
                }
                if !(fr.origin.x.is_finite() && fr.size.w.is_finite()) {
                    fail("button x");
                    return CenterVerdict::Refused;
                }
                cluster_right = cluster_right.max(fr.origin.x + fr.size.w);
                btns[idx] = (btn, sup, fr);
            }
            // ONE delta from the close button, applied to all three (AppKit's spacing survives).
            let close_x = btns[0].2.origin.x;
            let dx = super::traffic_light_dx(
                close_x,
                btns[0].2.size.w,
                cluster_right,
                super::TRAFFIC_LIGHT_TARGET_CENTRE_PT,
                leading_inset,
                super::TRAFFIC_LIGHT_GAP_PT,
            );
            // ── pass 2: write ──
            for (btn, sup, fr) in btns {
                // Desired bottom edge in WINDOW BASE coords, converted into the button's superview
                // space (fromView:nil = window base) — AppKit owns flipped/offset subtleties.
                // v0.9.68 (P1): the top the bar hangs from is the CONTENT VIEW's, not the frame's.
                let bottom = traffic_light_window_y(content_top, bar_h, fr.size.h);
                let p = msg_point_from_view(
                    sup,
                    sel(c"convertPoint:fromView:"),
                    CGPoint { x: 0.0, y: bottom },
                    std::ptr::null_mut(),
                );
                let flipped = msg_bool(sup, sel(c"isFlipped"));
                let y = traffic_light_origin_y(p.y, fr.size.h, flipped);
                msg_set_point(btn, sel(c"setFrameOrigin:"), CGPoint { x: fr.origin.x + dx, y });
            }
            LAST_FAIL_CENTER.lock().unwrap_or_else(|e| e.into_inner()).clear();
            {
                // ── v0.9.68 (§7 P5(1)): THE ACHIEVED-GEOMETRY LINE, CHANGE-ONLY ──────────────────
                // It was BOOT_LOGGED-once, and once-at-boot is a windowed pass: the four candidate
                // mechanisms behind the tester's "the lights sit slightly differently in fullscreen"
                // are ALL invisible to a line that never prints again. So it prints on change — and
                // fix tail T4 (skeptic F's Y1) is about what "change" means.
                //
                // v0.9.68 memoised the WHOLE COMPOSED STRING, every number in it at 0.1 pt. A
                // windowed live-resize moves `win_h`, `content_top` and the achieved y together, so
                // one drag wrote a line per frame per tenth of a point and buried the six lines of
                // this round's actual evidence. The memo is now a KEY, and the key is built out of
                // the DEVIATIONS the four mechanisms live in rather than the absolute geometry they
                // ride on. The line itself still reports every number at 0.1 pt; what changed is
                // which of them can make it print.
                //
                // The keys, and the mechanism each separates:
                //   * `posture`  — which arm placed these numbers (incl. a §6b demotion).
                //   * `δ = content_top − win_h`, at 0.1 pt — mechanism 4, the P1 divergence itself,
                //     and the windowed byte-identity proof (δ +0.0). It is structurally 0 windowed,
                //     so keying it FINELY costs nothing and a sub-point divergence still prints.
                //     The content-read fallback marker keys with it.
                //   * achieved y MINUS the y P1 asked for, at 0.1 pt — mechanism 3 (AppKit
                //     overriding our write) is a DISAGREEMENT, and the disagreement is what is
                //     stable across a resize; the absolute y is not (it follows the window height,
                //     which is precisely the spam).
                //   * achieved x, and the centre's distance from target, to whole points — both
                //     left-anchored, so neither moves under a resize.
                //   * `dx` (whole points) + `clamped` — mechanism 1, the silently-zeroing clamp,
                //     which used to be indistinguishable from "we asked for zero".
                //   * `win_h` BUCKETED TO 100 pt — the one size term that stays, so a genuinely new
                //     window/display size re-prints the full geometry while a drag across it costs
                //     a handful of lines rather than hundreds. (Deviation from the tail's literal
                //     "round win_h/content_top to whole points", which would still have written ~1
                //     line per point of a drag — the stated goal was a handful, and no mechanism is
                //     lost: each one is keyed above by its own deviation.)
                //
                // L30: the ACHIEVED geometry, not the requested one — every number below is re-read
                // off the buttons after the write. v0.9.62 (audit J11): …and converted into WINDOW
                // space before the line claims they are window-space numbers, because each button's
                // frame is in its SUPERVIEW's space (the title-bar container) while the inset it is
                // compared against is a window-space quantity. v0.9.68 converts the whole RECT rather
                // than an x with a y of 0, so the y half is window-space by the same construction as
                // the x half instead of by a second, differently-shaped conversion.
                let back = msg_rect(btns[0].0, sel(c"frame"));
                let mut cluster_right_after = f64::NEG_INFINITY;
                for (btn, _, _) in btns {
                    let fr = msg_rect(btn, sel(c"frame"));
                    cluster_right_after = cluster_right_after.max(fr.origin.x + fr.size.w);
                }
                // superview space → window base. `btns[0].1` is the shared superview (all three
                // standard buttons live in one container).
                let to_window = |x: f64| {
                    msg_point_to_view(
                        btns[0].1,
                        sel(c"convertPoint:toView:"),
                        CGPoint { x, y: 0.0 },
                        std::ptr::null_mut(),
                    )
                    .x
                };
                let (win_before, win_after, win_cluster_before, win_cluster_after) = (
                    to_window(close_x),
                    to_window(back.origin.x),
                    to_window(cluster_right),
                    to_window(cluster_right_after),
                );
                // The achieved BOTTOM edge in window base (y-up), against what P1 asked for. A rect
                // conversion, so a flipped container cannot make this number mean the top edge.
                let back_win = msg_rect_to_view(
                    btns[0].1,
                    sel(c"convertRect:toView:"),
                    back,
                    std::ptr::null_mut(),
                );
                let want_y = traffic_light_window_y(content_top, bar_h, btns[0].2.size.h);
                let centre = win_after + back.size.w / 2.0;
                let target = super::TRAFFIC_LIGHT_TARGET_CENTRE_PT;
                let want_dx = super::traffic_light_want_dx(close_x, btns[0].2.size.w, target);
                let clamped = (dx - want_dx).abs() > 1e-9;
                let line = format!(
                    "titlebar: lights geometry posture={} win_h {win_h:.1}pt content_top {content_top:.1}pt (δ {:+.1}{}) \
                     bar {bar_h:.0}px; target centre {target:.0}pt; \
                     close origin x {win_before:.1}→{win_after:.1}pt window-space (w {:.1}), y {:.1}pt vs want {want_y:.1}pt, \
                     centre now {centre:.1}pt, dx {dx:+.1} (want {want_dx:+.1}, clamped={}); \
                     cluster right {win_cluster_before:.1}→{win_cluster_after:.1}pt read back vs {leading_inset:.0}pt inset − {:.0}pt gap",
                    posture.map_or("(posture pass bailed)", |p| p.tag()),
                    content_top - win_h,
                    if content_read { "" } else { ", FALLBACK: contentView unreadable" },
                    back.size.w,
                    back_win.origin.y,
                    if clamped { "yes" } else { "no" },
                    super::TRAFFIC_LIGHT_GAP_PT,
                );
                // T4: the memo KEY. Both quantisers fold a rounded −0.0 back to +0.0, so a value
                // dithering either side of zero cannot print twice on its sign alone.
                let tenth = |v: f64| {
                    let r = (v * 10.0).round() / 10.0;
                    if r == 0.0 { 0.0 } else { r }
                };
                let whole = |v: f64| {
                    let r = v.round();
                    if r == 0.0 { 0.0 } else { r }
                };
                let key = format!(
                    "{}|d{:+.1}{}|dy{:+.1}|x{:.0}|c{:+.0}|dx{:+.0}|{}|h{:.0}",
                    posture.map_or("bailed", |p| p.tag()),
                    tenth(content_top - win_h),
                    if content_read { "" } else { "!" },
                    tenth(back_win.origin.y - want_y),
                    whole(win_after),
                    whole(centre - target),
                    whole(dx),
                    if clamped { "clamped" } else { "free" },
                    whole(win_h / 100.0) * 100.0,
                );
                let mut last = LAST_GEOM.lock().unwrap_or_else(|e| e.into_inner());
                if *last != key {
                    *last = key;
                    log_event(&line);
                }
            }
            CenterVerdict::Placed
        }
    }
}

// ───────────── v0.9.59 (S2 ruling 1): the PRE-SHOW macOS main-screen probe ─────────────
// The whole geometry defect (findings §B) is that Falcon had NO screen data before `app.run()`:
// winit reports no monitor pre-show (the v0.9.7 (0,0) contract) and there is no GetSystemMetrics
// analogue, so the restore fed AppKit a physical size with nothing to convert it by. AppKit itself
// has always been able to answer — `NSScreen.mainScreen` is live the moment the process talks to
// the window server. House style: raw objc shims like mac_colorsync/mac_titlebar, zero new crates.
// ABI note (same as mac_titlebar): the CGRect by-value return rides plain objc_msgSend, correct on
// arm64 — the branch's only Mac target; x86_64 would need objc_msgSend_stret.

/// The probe's answer, all sizes in PHYSICAL px (points x backingScaleFactor).
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct MacScreen {
    /// The full panel — the value MAC_SCREEN (scrub resolution / bench tiers) wants.
    pub full: (u32, u32),
    /// `visibleFrame`: menu bar and Dock excluded. This is the rect AppKit CLAMPS a window into,
    /// so it is the basis for both the fit check and the screen-fill latch guard.
    pub visible: (u32, u32),
    /// backingScaleFactor (1.0 non-Retina, 2.0 Retina) — the divisor the pre-show resize needs.
    pub scale: f64,
}

/// Probe once, cache forever (the screen can change, but every consumer here is a boot-time or
/// validation-time decision, and the post-show winit monitor is the authoritative later source).
#[cfg(target_os = "macos")]
static MAC_SCREEN_PROBE: std::sync::OnceLock<Option<MacScreen>> = std::sync::OnceLock::new();

/// The cached pre-show main-screen probe; `None` when AppKit had no screen to give (never a panic).
#[cfg(target_os = "macos")]
pub(crate) fn mac_screen_probe() -> Option<MacScreen> {
    *MAC_SCREEN_PROBE.get_or_init(|| unsafe { mac_screen::probe() })
}

/// The probe's VISIBLE frame in physical px, or (0,0) when unavailable — the "unknown screen never
/// accuses anything" input to [`rect_fits_monitor`].
///
/// v0.9.62 (B1.5 / C5 re-audit): with the ≥95% latch guard deleted this cache has exactly ONE
/// surviving consumer — the post-show restore validator — and it is the WRONG source for it: this is
/// the MAIN screen, cached pre-show, while the validator is asking about the screen the WINDOW ended
/// up on. That consumer now calls [`mac_window_visible_phys`] first and only falls back here (logged)
/// when the window's own screen cannot be read. The two caches C5 found unreconciled (MAC_SCREEN vs
/// MAC_SCREEN_PROBE) therefore no longer disagree about anything that decides a window's size.
#[cfg(target_os = "macos")]
pub(crate) fn mac_screen_visible_phys() -> (u32, u32) {
    mac_screen_probe().map(|s| s.visible).unwrap_or((0, 0))
}

/// v0.9.62 (B1.5): the visible frame of the screen THIS WINDOW is on, in physical px — read live,
/// never cached, because the whole point is that it can differ from the main screen and can change
/// under the window. `None` when any objc step is unavailable (the caller then says so and falls
/// back to the pre-show main-screen probe rather than guessing).
///
/// `[[view window] screen]` is the authoritative "which display does AppKit consider this window to
/// be on", and `visibleFrame` is the rect AppKit actually CLAMPS a window into (menu bar and Dock
/// excluded) — the same basis the fit predicate wants. Cannot be executed on the Windows host:
/// compile-gated only, field-proven by tester round 5.
#[cfg(target_os = "macos")]
pub(crate) fn mac_window_visible_phys(ns_view: *mut std::ffi::c_void) -> Option<(u32, u32)> {
    // SAFETY: every step is nil-checked inside; nothing is retained or released (all borrowed).
    unsafe { mac_screen::window_visible(ns_view) }
}

#[cfg(target_os = "macos")]
mod mac_screen {
    use super::log_event;
    use std::ffi::{c_char, c_void, CStr};

    type Id = *mut c_void;
    type Sel = *mut c_void;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGPoint {
        x: f64,
        y: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGSize {
        w: f64,
        h: f64,
    }
    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CGRect {
        origin: CGPoint,
        size: CGSize,
    }

    // Same-signature re-declares of the three runtime symbols in `mac_colorsync` and `clipboard::mac_clipboard` →
    // identical types, so the `clashing_extern_declarations` lint stays quiet.
    #[link(name = "objc", kind = "dylib")]
    extern "C" {
        fn objc_getClass(name: *const c_char) -> Id;
        fn sel_registerName(name: *const c_char) -> Sel;
        fn objc_msgSend();
    }
    unsafe fn sel(name: &CStr) -> Sel {
        sel_registerName(name.as_ptr())
    }
    unsafe fn msg_id(recv: Id, op: Sel) -> Id {
        let f: unsafe extern "C" fn(Id, Sel) -> Id =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op)
    }
    unsafe fn msg_rect(recv: Id, op: Sel) -> CGRect {
        let f: unsafe extern "C" fn(Id, Sel) -> CGRect =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op)
    }
    unsafe fn msg_f64(recv: Id, op: Sel) -> f64 {
        let f: unsafe extern "C" fn(Id, Sel) -> f64 =
            std::mem::transmute(objc_msgSend as unsafe extern "C" fn());
        f(recv, op)
    }

    /// Points -> physical px, rejecting anything that isn't a plausible screen dimension.
    fn phys(points: f64, scale: f64) -> Option<u32> {
        let v = points * scale;
        (v.is_finite() && v > 100.0 && v < 32_768.0).then_some(v as u32)
    }

    /// `[[NSScreen mainScreen] frame / visibleFrame / backingScaleFactor]`. Every step checked; any
    /// miss returns None and logs ONE line (the caller then behaves exactly as pre-v0.9.59).
    pub(super) unsafe fn probe() -> Option<super::MacScreen> {
        let cls = objc_getClass(c"NSScreen".as_ptr());
        if cls.is_null() {
            log_event("screen probe (pre-show): failed (no NSScreen class)");
            return None;
        }
        let screen = msg_id(cls, sel(c"mainScreen"));
        if screen.is_null() {
            log_event("screen probe (pre-show): failed (no main screen)");
            return None;
        }
        let scale = msg_f64(screen, sel(c"backingScaleFactor"));
        let scale = if scale.is_finite() && (1.0..=8.0).contains(&scale) { scale } else { 1.0 };
        let f = msg_rect(screen, sel(c"frame")).size;
        let v = msg_rect(screen, sel(c"visibleFrame")).size;
        let (Some(fw), Some(fh)) = (phys(f.w, scale), phys(f.h, scale)) else {
            log_event("screen probe (pre-show): failed (implausible frame)");
            return None;
        };
        // A bad visibleFrame degrades to the full frame rather than killing the probe.
        let visible = match (phys(v.w, scale), phys(v.h, scale)) {
            (Some(vw), Some(vh)) => (vw, vh),
            _ => (fw, fh),
        };
        let out = super::MacScreen { full: (fw, fh), visible, scale };
        log_event(&format!(
            "screen probe (pre-show): main screen {}x{} px (visible {}x{}, scale {:.2}) via NSScreen",
            fw, fh, visible.0, visible.1, scale
        ));
        Some(out)
    }

    /// v0.9.62 (B1.5): `[[[view window] screen] visibleFrame]` x its OWN backingScaleFactor, in
    /// physical px. The post-show answer to "how big is the screen this window is on" — which is the
    /// question the restore validator was asking the pre-show MAIN-screen cache. Silent on failure
    /// (the caller logs the fallback it took); nothing is retained, so nothing leaks.
    pub(super) unsafe fn window_visible(ns_view: Id) -> Option<(u32, u32)> {
        if ns_view.is_null() {
            return None;
        }
        let window = msg_id(ns_view, sel(c"window"));
        if window.is_null() {
            return None;
        }
        let screen = msg_id(window, sel(c"screen"));
        if screen.is_null() {
            return None; // off-screen / minimized — AppKit has no screen for it right now
        }
        let scale = msg_f64(screen, sel(c"backingScaleFactor"));
        let scale = if scale.is_finite() && (1.0..=8.0).contains(&scale) { scale } else { 1.0 };
        let v = msg_rect(screen, sel(c"visibleFrame")).size;
        match (phys(v.w, scale), phys(v.h, scale)) {
            (Some(w), Some(h)) => Some((w, h)),
            _ => None,
        }
    }
}
