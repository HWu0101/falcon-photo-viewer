# Falcon's winit changes

This is winit 0.30.13, published source revision
`e9809ef54b18499bb4f2cac945719ecc2a61061b`, under its Apache 2.0 licence.
The original licence remains in `LICENSE`.

## The Mac toolbar's drawing surface

The `falcon-macos-hosted-view` feature and the explicit per-window
`with_falcon_hosted_view(true)` opt-in let Falcon move its toolbar's drawing surface
into the main window's title bar. The window delegate keeps that surface alive,
reads its size and coordinate system from its current host, preserves the original
event addresses, and avoids making a hosted view its hidden window's first responder.
Every view refuses AppKit's window-drag propagation (`mouseDownCanMoveWindow` is
false, hosted or not): Falcon draws its own title bar and handles its buttons, drag
and double-click itself, so AppKit never also moves, zooms or minimises the window
for the same mouse event. A window created with a transparent title bar (Falcon's
main window) has no title-bar separator line (`titlebarSeparatorStyle` none).

Changed files: `Cargo.toml`, `src/platform/macos.rs`,
`src/platform_impl/macos/view.rs`, `src/platform_impl/macos/window_delegate.rs`.
Details and native verification: `docs/platforms/macos/winit-hosting.md` in Falcon.

## Diagnostic Windows wheel observation

`src/falcon_scroll.rs`, exported through `src/lib.rs`, provides an application-installed
observer. `src/platform_impl/windows/event_loop.rs` calls it once for each
`WM_MOUSEWHEEL` and `WM_MOUSEHWHEEL` message, before forwarding the wheel event. It
preserves the receiving window ID, monotonic receive time, original signed raw
amount, axis, whole-notch classification and exact phase passed on. Horizontal raw
amounts are observed before winit's existing sign inversion.

Falcon enables the observer only while Diagnostic logging is On. The disabled
source path is a relaxed flag check, without a clock read, allocation or TLS lookup.
The enabled source path allocates nothing per message. The observer measures input;
it changes no event amount or phase itself. It records the selected phase described below. The Mac backend never
calls it. Falcon uses fixed-memory episode arithmetic and writes the completed
episode into `glass-perf.log`.

`scripts/winit-upstream-sha256.json` in Falcon records the 217 original package
files. `scripts/test-winit-hosted-patch.py` allows exactly the declared modified
and added paths and requires every other original file to retain its upstream bytes.

## Windows scroll test instrument

Falcon initializes `FALCON_SCROLL` once at startup through `src/falcon_scroll.rs`
and logs the returned `boot:` line. Unset or `glide` keeps `TouchPhase::Moved`.
In `touchpad`, the first raw amount that is not a multiple of 120 and every subsequent message
map to `TouchPhase::Cancelled` until 300 ms pass without input, the scroll trace's gap between episodes.
Whole-notch scrolls keep `Moved`. A first fractional notch interrupts any glide already running.
`direct` maps every message to `Cancelled`. Any other value keeps `Moved` and the boot line says
it is unknown. Only `touchpad` reads a clock and keeps the last immediate message's time on the
event thread. The default only reads the cached mode and returns `Moved`.

Both `WM_MOUSEWHEEL` and `WM_MOUSEHWHEEL` select the phase before the diagnostic
observer and forward that same phase. Original deltas, normalization, horizontal
sign inversion, modifiers and event dispatch are unchanged. Slint 1.17 applies
`Cancelled` wheel input to its Flickable lists at once instead of starting its
180 ms glide. Falcon's own wheel callbacks still get the same deltas and keep
their motion. This is a test instrument, not a new default or a saved setting;
it does not provide an 80 ms mouse-wheel ease in every list. The module is exported
only on Windows, and no Mac backend source or behavior changes.

The module's mapping, exact boot words and startup-only selection have Rust rows;
each is checked against a compiling deliberately broken variant. The rows do not
prove the feel of a variant or results on other hardware.

## Windows message order and scroll diagnostics

Windows gives repaint messages priority over the thread timer that delivers Precision Touchpad
coasting. Continuous repaints can delay the next scroll. In `src/falcon_pump.rs`, the normal
Windows loop checks for a waiting `WM_TIMER` first. If none waits, or on the turn after a timer,
the loop asks Windows for any message. Normal repaint requests go straight to `RedrawWindow`.

Falcon reads `FALCON_PUMP` once before its first window. Unset and `timers` select the normal
order. An unknown value does the same and the boot line lists the choices. In `off`, every
retrieval is unfiltered and repaint requests are immediate. In `yield`, every retrieval is
unfiltered and repaint requests wait until winit finds the queue empty. In `both`, the loop uses
timer priority and waits for an empty queue to release repaints. A pending deferred request keeps
winit from sleeping. Cross-thread deferred requests use winit's owning-thread executor, and
destroying the window removes its pending request.

The diagnostic retrieval seam uses one relaxed combined flag read per turn. Its bounded scroll
record includes source and extra-info, retrieved versus sent wheel delivery, queue age on Windows'
tick clock, monotonic episode times, retrieval gaps, timer/input/paint/post queue observations,
dispatched paints and a census by identifier/window class, including the 400 ms before long-gap
wheels. It reads no window title or device path. The HID boot census only counts usage 0x0D/0x05.
The source bridge adds these samples to `RawWheel`; Falcon attaches the completed pump record to
its existing scroll line. Logging Off resets the diagnostic record without changing a variant.

The module's rows use native internal paints on an unseen private desktop. They check the
waiting timer under continuous repaint, Windows' order in `off`, the unfiltered turn after
a timer, and the timer, wheel and paint sequence in `timers` and `both`. The diagnostic rows
check queue age, source, census, timer queue status and nested identical wheel messages.

Changed source: `src/falcon_pump.rs`, `src/falcon_scroll.rs`, `src/lib.rs`,
`src/platform_impl/windows/event_loop.rs`, `src/platform_impl/windows/window.rs` and `Cargo.toml`
(the private-desktop Windows API feature).

Falcon patch: `falcon_paint.rs` exposes a diagnostic-only, window-scoped WM_PAINT delivery identity
and whether winit has an app redraw pending before its native flag clears. Nested deliveries restore
the outer identity. The Windows WM_PAINT branch creates this scope before forwarding RedrawRequested.
When diagnostics are off the scope returns at one relaxed flag test and does not read window state.
This does not request, delay or suppress a paint. Slint uses the evidence to distinguish an unsolicited
Windows paint from an unexplained or coalesced application frame.

`Cargo.toml` also sets `[lints.rust] warnings = "allow"`: Cargo does not cap a path dependency's
lints, and this copy's own warnings are not Falcon's to fix (Falcon's lint table covers only its
workspace members). It changes no code. Keep it on a newer version.
