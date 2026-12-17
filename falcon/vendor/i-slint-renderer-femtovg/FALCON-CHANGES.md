# Falcon changes to i-slint-renderer-femtovg 1.17.0

Source: the published i-slint-renderer-femtovg 1.17.0 crate (Slint's FemtoVG renderer), licensed under
GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0; Falcon uses it under
the Slint Royalty-free licence 2.0, which allows modification and distribution of a modified copy as part
of an application. The original licence files (`LICENSES/`) and source notices are retained.

Each entry says what the change is, why it is there, and what to put back on a newer version of the
renderer. The changed places in the source carry a comment that starts `Falcon`.

2026-11-12 (Falcon's glass trial, stage 5a): a mid-frame "backdrop" hook for the wgpu backend.

- `backdrop.rs` (new): an application registers wgpu textures as markers and a hook. When the item
  renderer reaches an `Image` whose source is a marker, it asks the hook which part of the frame it reads,
  flushes what has been drawn so far only if something drawn since the last flush lies in that part
  (femtovg's `Canvas::pending_bounds`), lets the hook record its commands, and submits the flush and the
  hook's commands in one `queue.submit`; the image is then drawn as usual. A marker inside a Slint layer
  is reported to the hook (`in_layer`) and never flushed for. A registered marker whose picture was not made
  in the frame (the hook declined, the frame cannot be read, a layer) is not drawn in that frame.
- `itemrenderer.rs`: the marker check in `draw_image_impl` (one thread-local read when nothing is
  registered) and the `backdrop_marker` method.
- `lib.rs`: the module; `GraphicsBackend::backdrop_target`, `submit_with_backdrop` and
  `submit_backdrop_only` (defaults that do nothing); the two closures handed to the item renderer.
- `wgpu.rs`: the window and texture backends hand out the frame when it can be copied; the window's
  swapchain carries `COPY_SRC` only while the application asks for it (`backdrop::set_frame_copy_wanted`,
  applied before the next frame is acquired) and the surface offers it. Otherwise it is configured exactly
  as upstream does.

With no marker registered nothing of this runs and the pictures are the unpatched renderer's, byte for
byte (pinned by `falcon/native/platform-tests/backdrop.rs`). It needs femtovg's partial flush
(`vendor/femtovg/FALCON-CHANGES.md`). Upstream Slint 1.19 (unreleased at the time) does the same thing for
its own `backdrop-blur`; no public mid-frame hook exists in any released version.

2026-11-12 (Falcon's glass trial, stage 5b): the window's rounded corners without a layer.

- `backdrop.rs`: `set_window_corner_erase(Some((radius, background)))`. A frameless window whose content
  sits under one rounded clip puts everything, every marker included, into a Slint layer (a clip with a
  corner radius renders into a layer), where the hook cannot read. The application drops that clip and
  asks for this instead.
- `lib.rs`: after every item of the frame and before the drag image, it calls
  `backdrop::draw_window_corner_erase`, which gives the edge what the clip's layer gave it.
  Nothing is drawn unless the application asks for it.
- `backdrop.rs`: `draw_window_corner_erase` restricts shading to the four corner squares and their soft
  edges. With the shader mask alone, each corner background shades a window-sized quad. The hardware
  rectangle limits that work to the corner square including its soft edge. Each corner draws its outside, anti-aliased, with `DestinationOut` (alpha 1 beyond the fringe,
  one minus the rounded rectangle's coverage on it: the frame is kept by that coverage), its arc built
  as femtovg's `rounded_rect` builds it (the same cubic, the same direction and end tangents) and
  oriented as a solid, so it is flattened to the same points; then the clipping element's background
  under the edge with `DestinationOver`: the window's rounded rectangle by its exact coverage
  (femtovg's `Canvas::fill_rounded_rect_exact`, the route the element's own background takes since R2
  below), held to the corner's square by femtovg's wgpu hardware scissor around its shader mask; under a rotated canvas, where that route does not
  draw, the corner square's part of the rounded rectangle as a path.
  The picture is the clip's wherever the content at the edge is opaque, and nothing outside the four
  corner squares changes even over translucent content (pinned by `platform-tests/backdrop.rs` at 100,
  125, 150, 175, 200 and 225 %).

2026-11-12 (Falcon's glass trial, after wave 5c): a marker's main-thread time, split.

- `backdrop.rs`: `MarkerStat` also carries `flush_micros` (the renderer's flush of what was drawn before
  the marker), `build_micros` (the hook's `encode`) and `submit_micros` (the `queue.submit`), each timed
  inside the existing total `micros`.
- `itemrenderer.rs`, `lib.rs`: the flush-and-submit closure returns the flush's and the submit's times;
  the item renderer times the hook's `encode`. Nothing else changes, and nothing runs with no marker.

2026-11-12 (Falcon's glass trial, after wave 5c): optional device features.

- `backdrop.rs`: `set_optional_device_features` (Falcon asks for `TIMESTAMP_QUERY` at every launch, for
  its performance log), `request_device_with_optional`, and `init_instance_adapter_device_queue_surface`:
  for a window with an `Automatic` wgpu configuration while optional features are set, i-slint-core's own
  `Automatic` path step for step (the same instance, surface, adapter selection and device descriptor,
  and the same panics), with the required features plus whichever optional ones the adapter Slint's
  selection picked offers. Any other configuration, or no optional features, goes to i-slint-core's
  function unchanged. Upstream knows only required features, which panic on an adapter without them.
- `wgpu.rs`: `set_surface` calls the function above instead of i-slint-core's.

2026-11-15 (Falcon's new look, step A2): a stroked `Path`'s fit offset in physical pixels.

- `itemrenderer.rs` (`draw_path`): Slint fits a path into its element less the stroke width and returns an
  offset of half the stroke width in logical pixels; the path's points are multiplied by the scale factor
  before drawing. Upstream applies the offset without the scale factor, so a 1.4 px stroked path sits 0.7
  physical pixels from its element's corner at every scale instead of 0.7 times the scale (0.35 physical
  pixels up and left of its place at 150 %, 0.7 at 200 %; right at 100 %). Falcon multiplies the offset by
  the scale factor like the points. Fills without a stroke (offset 0) and every other item are as
  upstream draws them; at 100 % nothing differs. To re-apply: the scale factor wherever `draw_path`
  uses the fit's offset (the path route's `translate`, and R3's mask route below).

2026-11-16 (Falcon's rendering round, A10 R1): every shape's anti-alias rim one real pixel wide.

- `lib.rs`: after each `femtovg_canvas.set_size(.., scale)` (the frame's and the one after the
  BeforeRendering notifier), when `scale` (the scale factor rounded up) is above 1, call
  `set_path_antialias(1.0, PATH_TESS_TOL)` (Falcon's femtovg patch): the coordinates are in
  physical pixels, so the fringe is one physical pixel, not `1 / scale` (half a pixel at 125
  to 200 %, the cause of stepped curves, square-looking round ends and narrow switches'
  ends), and curves are flattened to `PATH_TESS_TOL = 0.0025` (a chord strays at most about
  0.017 px from a circle of radius 3 to 60 px; upstream's 0.125 let it stray 0.05 px on a
  10 px radius and 0.1 px on a 20 px one). At 100 % nothing is called and nothing changes,
  byte for byte. Measured (Falcon's `stage_look` shapes set, against an 8 x 8 supersampled
  reference): a flat edge a quarter into a row reads 0.251 (exact 0.251; before 0.000); a
  60 px circle's largest error 0.047 to 0.055 at 125 to 200 % (before 0.26 to 0.28).

2026-11-16 (Falcon's rendering round, A10 R2): rectangles in plain colours by their exact coverage.

- `itemrenderer.rs` (`draw_border_rectangle`): when the background and the border are each a plain
  colour or transparent, the rectangle goes to Falcon's femtovg `Canvas::fill_rounded_rect_exact`
  (the CSS border model, four radii) before the path route; a gradient, or a canvas transform
  other than a translation with a uniform scale (rotated windows), keeps the path route (with
  R1's one-pixel fringe). Measured (Falcon's `stage_look` shapes set against its 8x reference):
  rounded rectangles with and without a border within 0.012 to 0.020 at 100 to 200 % (path route
  0.05 to 0.11 with R1), the on switch 69.00 real px wide at 150 % (exact 69.00; the path route,
  which insets the outline by half the border for fill and stroke, gave 66.7) with no notch.
- `backdrop.rs` (`draw_window_corner_erase`): the background pass under the window's rounded edge
  is the same exact rounded rectangle (see the corner erase's entry above), so the erase gives the
  rounded clip's picture with the clip element's own background drawn by the exact route.
To re-apply: the block in `draw_border_rectangle`, before the path route, that tries the exact
route and returns when it drew, and the exact pass in `draw_window_corner_erase`.

2026-11-17 (Falcon's rendering round, A10 R3): small paths in plain colours drawn as letters are.

- `exact_paths.rs` (new), `itemrenderer.rs` (`draw_path`, `set_exact_paths`), `lib.rs` (the store in
  `FemtoVGRenderer`, `begin_frame` before each frame's item renderer, `forget` in `reset_canvas`
  and at the window's teardown; `set_exact_paths`, `exact_paths_stats`, `reset_exact_paths_stats`
  and `ExactPathsStats` exported for Falcon's tests). A `Path` whose fill and stroke are plain
  colours, with `anti-alias` on, under a pure translation, whose box with its stroke's reach is at
  most 128 real pixels a side, is outlined by zeno (femtovg's re-export: fill with its rule, or
  stroke with its width, ends, joins and miter limit) four times larger than drawn and averaged,
  at its place in 64ths of a pixel, kept as an alpha mask in a 1024 x 1024 Gray8 atlas page, and
  drawn as one tinted quad on whole pixels through femtovg's glyph route (so the scissor, the
  opacity and the composite operation apply as for text). Anything else takes the path route as
  before: a gradient, `anti-alias: false`, a scaled or rotated canvas, a larger path (the start
  screen's 60 px folder from 225 %), and a path whose key changed on three draws in a row (an
  animated shape or a slide through sub-pixel places) until it is drawn with the same key again.
  A frame in which a path took the path route for that reason asks the window for one more frame
  (`draw_path`, `ExactPaths::streak_fell_back`; once a frame) and marks the layer it was drawn
  into to be drawn again then, so a shape that has come to rest is drawn by its mask in the next
  frame instead of staying on the path route until something else repaints; a frame with no such
  path asks for nothing. A full page is retired and deleted at a later frame's start, never overwritten (quads already
  queued read it). zeno bevels every miter join sharper than a right angle whatever the limit:
  a path of closed straight outlines (the rating star) is stroked here as the even-odd fill of
  its two offset outlines, mitred as SVG mitres; any other path with such a join takes the path
  route. Measured (Falcon's `stage_look` shapes set, 48 icons at three sub-pixel places against
  the 8x reference drawn by the path route): the largest error 0.051 / 0.063 / 0.051 / 0.059 /
  0.067 at 100 / 125 / 150 / 175 / 200 % (the path route: 0.31 to 0.37); the speed icon within
  0.014 px of its exact centre (the path route: up to 0.155); a path changing every frame for 120
  frames made 3 masks and then took the path route.
- `itemrenderer.rs` (`draw_path`, the path route): which contours are holes. femtovg is told per
  contour whether it is a solid or a hole and puts the anti-alias rim accordingly. Upstream called
  every contour of one fixed direction a hole (and left the closing edge out of its sum), so a
  shape drawn clockwise, alone, was filled as a hole: its rim lay outside it, a whole rim's width
  too big on every side (a filled pennant's half-covered top row read 0.62, exact 0.50). Now the
  path's largest contour is a solid whichever way it was drawn, and every other contour is a solid
  if it runs the same way and a hole if it runs the other way. The filled region itself (the
  fill rule) is unchanged; only the rim's side. This is also what makes the 8x reference of
  Falcon's shapes set exact for filled icons.
To re-apply: add the module and its three hooks in `lib.rs`; in `draw_path` replace upstream's
`OrientationCalculator` loop by the two passes, and put the mask block before the `save_with`,
with its request for one more frame (the field `paths_moving` of `GLItemRenderer`).

2026-11-17 (Falcon's rendering round, A10 R4): the menus' row icons fitted to the pixel grid.

- `exact_paths.rs` (`FIT_MITER`, `Fit`, `fit`, `fit_snap`; `ExactPaths::draw` takes `fitting`),
  `itemrenderer.rs` (`draw_path` reads the signal). A `Path` with ROUND joins whose
  `stroke-miter-limit` is exactly `FIT_MITER` (-2.0) is a row icon of a list-like menu (Falcon's
  `MenuGlyph`, `native/ui/glyphs.slint`, `fit-signal`: the one component that sets it). In the
  mask route, where the true device place is known, its commands are fitted as a font's hinting
  fits a letter, before the mask is made: every straight axis-aligned segment of at least 3 app px
  is moved across itself so that the line is crisp (its centre on a pixel's middle when
  floor(width + 0.25) is odd, on a pixel's edge when even; a tie goes away from the element's
  centre); every point on the same line moves with it, a curve's control point next to a moved
  point too; a subpath with no such segment that touches a moved line moves whole; then, for a
  stroked path, square corners between two such segments are rounded by 0.6 app px on the line's
  centre. So Falcon keeps ONE drawing per icon (centred, unsnapped, square corners) at any scale.
  The signal is private: a miter limit means nothing to round joins, so the path route (a row icon
  larger than 128 px, or one sliding through sub-pixel places) and upstream draw the unfitted
  drawing unchanged, and a path without the signal is drawn exactly as R3 draws it.
  Measured: at 150 % at the menus' place the 23 fitted pictures are within 0.062 of the owner's
  set "E" rasterised independently; at 100 to 200 %, at four places, the flag's pole and the
  minimise icon's three level strokes are as few pixels wide as the line allows, the same on both
  sides, and weigh the line's width (Falcon's `stage_look` shapes set, `r4`).
To re-apply: the constants, `Fit`, `fit` and `fit_snap` in `exact_paths.rs`, the `fitting` argument
of `draw` (the fit runs first, on the commands plus the canvas's translation), and in `draw_path`
the `fitting` value built from the join, the miter limit, the stroke width and the element's size.

2026-11-17 (Falcon's rendering round, A10 R5): layers on whole real pixels.

- `itemrenderer.rs` (`LayerImage`, `layer_place`, `layer_for_here`; `create_layer_target`,
  `render_into_layer`, `visit_clip`, `render_and_blend_layer`), `lib.rs` (the exports). A layer is
  the texture that a clip with a radius, an opacity or a cached `Layer` draws its children into.
  Upstream draws the children from the layer's own origin and draws the texture back at that
  origin; when the origin is a part of a real pixel (a host at an odd place at 125, 150 or 175 %,
  or on half a pixel at any scale) the texture is resampled and everything in it, text and icons
  first, is smeared over two pixels. Now, under a plain translation, the children are drawn into
  the texture under the CURRENT translation less a whole number of pixels (so every position in
  the layer has the fraction it has on screen, and text and the row icons' fitting snap as they
  do when drawn directly), the texture is one texel larger each way, and it is drawn back from a
  whole pixel, one texel on one pixel. The cache's image type carries that phase
  (`LayerImage::phase`). i-slint-core's layer cache knows what the children read, not where the
  host is, so `layer_for_here` compares the cached phase with the current one: a host that is
  MOVING (another phase than at the last frame: a grid scrolling, a panel dragged) gets its cached
  layer back as it is, resampled as upstream does, and one more frame is asked for
  (`Window::request_redraw`); a host that has come to REST has its layer drawn again for that
  place, into the same texture; a layer that holds a resampled inner layer (`unsettled`; also a
  path drawn into it by R3's path route for its streak) is drawn again in the next frame. So one frame after anything stops (two for a layer in a layer), it is
  on whole pixels. Under a rotation or a scale a layer is drawn as upstream draws it.
  `set_aligned_layers(false)` gives upstream's way (Falcon's tests: timings, the falsifier), and
  `layer_stats` counts layers drawn, drawn again at rest, and drawn back resampled.
  Measured (Falcon's `stage_look` shapes set, `r5`): text and icons in a panel, a menu and a grid
  tile against the same drawn directly, at 100 to 200 % at an even place, an odd one and half a
  pixel: at most 1 of 255 (before: up to 203 of 255 on thousands of pixels at every place that is
  a part of a pixel). Drawing every moved layer again in every frame was measured first: a
  scrolling grid's frame went from 2.3 to 9.4 ms (70 tiles a frame), hence the rule for a moving
  host; with it the grid's and the filmstrip's scroll, Settings and the info panel opening and
  closing and the photo menu opening cost what they did (within the 0.3 ms between runs).
  NOT changed: the shadow image of `draw_box_shadow` is still drawn back from its own origin (a
  blurred edge resampled by a part of a pixel differs by under 1 of 255, and a phase in its cache
  key would run the blur again whenever a host moves).
To re-apply: the `LayerImage` type and the layer cache's alias, the four fields of `GLItemRenderer`
(`layer_spare`, `layers_moving`, `layer_unsettled`, `layer_frame`), `layer_place` and
`layer_for_here`, the padding and the spare texture in `create_layer_target`, the translation and
the returned image in `render_into_layer`, and `layer_for_here` with `drawn_from` in the two
callers.

2026-11-17 (Falcon's rendering round, A10 step 8, D): plain rectangles by their exact coverage.

- `itemrenderer.rs` (`draw_rectangle`): a plain rectangle (no radius, no border) in a plain colour goes the
  route of R2, `Canvas::fill_rounded_rect_exact` with radius 0, so an edge that lies a part of a real pixel in
  gives that pixel the share the rectangle covers. Upstream fills it without anti-aliasing (a pixel is in when
  its centre is), so such an edge snapped to the next whole pixel. A gradient, or a canvas transform the exact
  route does not draw, keeps upstream's fill. Measured (Falcon's `stage_look`, the row `rect_edges`): two 1 px
  lines one app px apart and a 20 px block, at a whole place and 0.37 app px from it, every thickness and edge
  within 0.01 real px at 100 to 200 % (upstream: the lines 2 and 1 real px thick at 125 %, 1 and 2 at 150 %,
  2 and 2 at 175 %, edges up to 0.50 real px off). In the window: at 125, 150 and 175 % one-pixel rows and
  columns at bars' and panels' straight edges change (largest 45 levels of 255); nothing at 100 and 200 %. Cost:
  the main window with the grid at 150 %, a median frame of 7.16 / 7.15 ms upstream's way, 6.97 / 7.23 ms this way.
  The owner's pick, 17 November 2026.
To re-apply: the block at the top of `draw_rectangle`, after the transparent check, that tries the exact route
for a plain colour and returns when it drew.

2026-11-17 (Falcon's rendering round, A10 step 8, B): a shadow's whole fall.

- `itemrenderer.rs` (`draw_box_shadow`): the shadow's texture leaves 1.5 times the blur round the shape (`pad`, 3
  sigma) for upstream's blur (2 sigma), so the longer fall of femtovg's whole-bell blur filter (see
  `vendor/femtovg/FALCON-CHANGES.md`) is not cut. Upstream's filter cut the bell at about 1.2 sigma, so a 12 px
  shadow ended 5.5 to 8.8 app px from its shape for 17 and its outer corners were squarish (16 to 43 levels of 255
  from the Gaussian at 100 to 200 %). Measured (Falcon's `stage_look`, the row `shadow_falloff`): 1 to 2 levels at
  every scale, the shadow ending 15.3 to 16.5 app px out, the corner's 5 % contour 0.85 of the side's distance, as
  the Gaussian's. Cost at 150 %, a 480 x 640 app px shape: the first frame (the texture made and blurred) 5.28 /
  5.33 ms upstream's way, 5.28 / 5.25 ms this way; a steady frame 1.05 to 1.07 ms both. It shows with Glass off (a
  panel's shadow) and on the tiles' hover lifts and glows; on the glass the glass draws its own shadow. The
  owner's pick, 17 November 2026.
To re-apply: `pad` in `draw_box_shadow` (the texture's size, the shape's place in it, the translation when it is
drawn) as `blur * 1.5`.

2026-11-18 (the lost-device fix): `pub use femtovg;` (`lib.rs`, hidden from the docs), so Falcon's renderer rows
(`native/platform-tests/backdrop.rs`) can drive the vendored femtovg's flushes directly, two flushes encoded before
either is submitted, which Slint's own path never does. Nothing the app runs uses it. To re-apply: the one
`pub use` line after `pub use wgpu::FemtoVGWGPURenderer;`.

2026-11-18 (the glass log's every part): for Falcon's glass log, which now times every part of a frame on the GPU and
counts the frame's submits. `wgpu.rs`: a plain per-thread count of the frame submits (`note_submit` beside the
`queue.submit` of `submit_commands`, `submit_with_backdrop` and `submit_backdrop_only`, in both graphics backends; the
snapshot’s read-back is not counted), read with `submits()`. At first rendering setup and after canvas replacement,
the WGPU backends register the window and its canvas by weak reference. `backdrop::pass_timestamp_target` looks up that
window’s own femtovg timestamp slot when the application creates its GPU state. The main window’s clear and ordinary
passes use this slot. A toolbar or another canvas remains independent, including on the same device.
To re-apply: the thread-local submit counter and its six `note_submit()` calls in `wgpu.rs`; the
`register_timestamp_canvas` setup call in `lib.rs` and its window and texture backend implementations in `wgpu.rs`;
the weak window/canvas registry, lookup and public exports in `backdrop.rs`. See `vendor/femtovg/FALCON-CHANGES.md`.

Falcon patch: Windows requests one queued frame for input responsiveness. macOS keeps the released
request of two because one is untried there. On either platform, `FALCON_FRAME_LATENCY=1` or `=2`
selects that request. The shared default lives in `wgpu.rs` (`default_frame_latency` and
`DEFAULT_FRAME_LATENCY`). In `backdrop.rs`, `set_frame_latency`
sets the request before window creation. In `wgpu.rs`, `set_surface` stores the request in
`desired_maximum_frame_latency`. Resizes, changes to `COPY_SRC` and recovery after a surface loss
reuse that configuration. The driver clamps the request to the range it supports.
To re-apply: keep the shared platform default in `wgpu.rs`. In `backdrop.rs`, keep the
`FRAME_LATENCY` static and its `set_frame_latency` and
`frame_latency` functions. In `wgpu.rs`, copy the request into the configuration in `set_surface`
before calling `surface.configure`.

2026-11-18 (fewer render passes, the second laptop build): an element at opacity exactly 0 is not drawn
(`itemrenderer.rs`, `visit_opacity`).
Upstream draws an `Opacity` item whose value is not 1 and whose element has children into a layer of its own
(`render_into_layer`: a pass into the texture, a whole-layer clear, the children, a pass back) and blends it at its
opacity, also at 0; one without children is drawn with its children at global alpha 0. Both leave the target as it
was (a premultiplied source-over blend at alpha 0 writes the destination back unchanged). Every thumbnail of Falcon's
folder grid holds two corner badges resting at opacity 0 with children, so a tile drawn again cost six render passes
where two show anything, and a grid refill about 200 in one frame: the frames in which the owner's laptop lost its
graphics device (each pass is two raw command buffers inside wgpu-core's `finish`). Now, when the opacity (the
property's value after its animation; an ended animation lands exactly on its target) is exactly 0.0, the item
releases its cached layer, if any, and returns `ContinueRenderingWithoutChildren`: no layer, no draw, the children
not visited. 0.001 is drawn as before. What the skipped visit did besides drawing, and why nothing needs it:
- the cached layer: released, as the function already does for an element that needs no layer, so the layer is drawn
  from its current content when the element shows (keeping it would hold a texture and its stencil for every hidden
  badge, and rest on a dependency tracker the skipped frames did not re-read);
- a backdrop marker inside: none of Falcon's 56 lies under an opacity that reaches 0; a marker image whose own
  opacity is 0 is childless, and at global alpha 0 `backdrop_marker` already declined it without a record, so the
  hook sees the same;
- pictures, glyphs and small-path masks inside are made at the element's first visible frame instead of while hidden
  (uploads land at that frame's submit, before its draws);
- `LAYER_STATS` no longer counts the hidden layers.
Falcon's 106 reference frames are unchanged byte for byte; rows in `native/platform-tests/backdrop.rs`
(`an_element_at_opacity_0_costs_no_pass_and_leaves_the_target_as_without_it`,
`a_layer_shown_again_after_opacity_0_draws_its_current_content`) and the pinned pass counts of
`native/platform-tests/stage_look_passes.rs`.
To re-apply: the `if opacity == 0.0` block at the top of `visit_opacity`.

2026-11-18 (fewer render passes, the second laptop build): one view of the window's frame per frame (`wgpu.rs`).
`WGPUWindowSurface::render_output` converted the acquired frame's texture into femtovg's `WGPURenderOutput` at every
call, which makes a new texture view (`From<&wgpu::Texture>`), and it is called at every flush of a frame (the clear
before the scene, each mid-frame flush of the backdrop hook, the frame's last). Now `WGPUWindowSurface::Surface` holds
the frame and an empty `OnceCell`; `render_output` makes the first view after `RenderingSetup` installs the
application's handlers, and subsequent flushes share it;
the view is dropped before the frame is presented. The `WGPURenderSource` enum is gone. The snapshot and the texture
backends already held their output. Nothing drawn changes. A real swapchain frame cannot be acquired headless, so the
row `the_window_surface_makes_one_view_of_its_frame_per_frame` (`native/platform-tests/backdrop.rs`) reads this file.
To re-apply: the second field of `Surface`, its use in `render_output`, `backdrop_target` and `present_surface`, and
the empty output cell made when the frame is acquired.

2026-11-18 (the laptop log, the second laptop build's job 3): what Falcon's glass log needs to say what the interface's
drawing costs and why frames are drawn (`backdrop.rs`, `itemrenderer.rs`, `wgpu.rs`). Nothing drawn or allocated changes.
- `backdrop.rs` re-exports femtovg's `PassInfo` and `PASS_KINDS` (what each render pass drew, told to the timestamp
  source when a pass ends; `vendor/femtovg/FALCON-CHANGES.md`), `itemrenderer::path_redraws`, and adds `ui_flushes()`
  (femtovg's count of flushes with commands, one command encoder each).
- `itemrenderer.rs`: `PATH_REDRAWS`, a thread-local count of the frames a path drawn by the path route asked for (one
  add beside that `request_redraw`, at most once a frame; a moving layer's request is already counted by
  `LAYER_STATS.resampled`). Read by the glass log's "why each frame was asked for".
- `wgpu.rs` notes the present mode of each configuration it makes (`set_surface`, with the modes the surface offers,
  and `resize`) in `backdrop::note_present_mode`; `backdrop::present_mode()` gives the mode in force, resolving
  `AutoVsync` and `AutoNoVsync` as wgpu-core 29 does (`present_mode_in_force`), for the glass log's start line.
To re-apply: the re-exports and `ui_flushes` in `backdrop.rs`; `PRESENT_MODE`, `note_present_mode`,
`present_mode_in_force` and `present_mode` there; the two `note_present_mode` calls after `surface.configure` in
`wgpu.rs`; `PATH_REDRAWS`, `path_redraws` and the add beside the path route's `request_redraw` in `itemrenderer.rs`.

2026-11-18 (laptop renderer recovery). After the rendering notifier finishes the frame, `lib.rs` checks
whether any flush of this canvas encountered a refused drawing buffer. On refusal it clears cached layers
and item graphics and holds the acquired window image without presenting it. Falcon patch: a per-renderer
timer requests one redraw after 16 ms, doubling the delay on repeated refusals up to 500 ms. Other redraw
requests skip acquisition and drawing during the wait. The first completed frame resets the delay.
The retry redraws the held image and restores its backdrop copy capability and format for this thread.
Reconfiguration and teardown release it first. Reusing the image also avoids consuming another swapchain
image on each retry on Vulkan, whose native discard is a no-op.
A texture target has no presentation step. Its retry redraws the caller's texture.
To re-apply: in `lib.rs`, keep `refusal_timer` and `refusal_wait_ms` in both renderer constructors.
In `internal_render_with_post_callback`, check the timer before acquiring a surface, start it on
refusal and reset the delay after `present_surface` succeeds. In `clear_graphics_context`, stop
the timer and clear the delay.

Falcon patch: `frame_trace.rs` keeps diagnostic demand by window adapter identity. The first actual
request supplies one primary class; later requests are counted as coalesced demand. Caller scopes
nest and apply only to requests for that window. Diagnostic toggles and adapter drop discard stale
demand. `lib.rs` scopes each render before acquisition and marks a frame drawn only after its size
and canvas checks. `wgpu.rs` wraps both real get_current_texture calls and the actual st.present
call. Acquisition attempts remain separate in the completed frame and sum per frame in Falcon's
log. A real present reports immediately after it returns; a texture-only draw reports at draw end
without surface times. Held retries and snapshots perform no acquisition call. The disabled paths
return before clocks, window inspection or TLS. These hooks change no scheduling or drawing.
The two Falcon-specific path/layer settling requests in `itemrenderer.rs` carry the `Falcon`
caller class at their actual request sites. They retain the existing path and layer counters as
supplementary evidence and request the next frame exactly as before.
`frame_trace::interval` exposes the enabled epoch so completed-frame consumers discard requester
and surface-call aggregates from a previous diagnostic interval without resetting ordinary glass
measurements.

Falcon patch (1 December 2026, the recorder for late pictures): a completed frame record also carries
`requested_at`, the instant of its first demand (one clock read at the first request for a frame, only
while the trace is enabled). Falcon's recorder (`native/src/late_frames.rs`) measures a picture's wait
from it. No scheduling or drawing changes.

Falcon patch: completed frame records also carry a unique draw identity and the actual present
completion instant. `surface_call` captures that instant immediately after the native present
returns and before observer work. `current_frame` lets glass evidence qualify only its own draw;
texture-only draws, refused frames and diagnostic resets cannot qualify a different present.
These fields add no clock when Diagnostic logging is off and change no presentation behavior.

2026-11-22 (the corner audit's findings 4 and 8): a shadow outside its shape only (`itemrenderer.rs`,
`draw_box_shadow`, `OUTSIDE_ONLY_SPREAD`, `OUTSIDE_ONLY_OPAQUE_EDGE_SPREAD`, `push_rect_with_radius`).
A drop shadow whose `spread` is exactly one of two values is drawn only outside its element's rounded rectangle: the
cached shadow texture is filled through a path made of its own rectangle with the element's rounded rectangle as a
hole (femtovg's stencil fill, in the same pass), so the shadow reaches the rounded corner. `OUTSIDE_ONLY_SPREAD` (-1/64
logical px): nothing is drawn at the shape's edge, so the hole is anti-aliased and the edge pixels keep 1 - coverage of
the shadow. `OUTSIDE_ONLY_OPAQUE_EDGE_SPREAD` (-1/32): an opaque frame is drawn over the edge with its coverage, so the
hole lies half a real pixel inside the edge with radii half a pixel less and is not anti-aliased: the shadow lies whole
under every pixel the shape covers in part and under none it covers wholly, as under an opaque element (with the
anti-aliased hole, an edge pixel half covered kept only a quarter of the shadow under the frame: 158 where legacy
blur's shadow gives 168 on the filmstrip's half-covered bottom row at 125 %). The spreads are private signals, as R4's
miter limit: femtovg draws no spread, so the values mean nothing else here; Falcon's `SlotShade`
(`native/ui/filmstrip.slint`, `to-curve`, `opaque-edge`) is the one element that sets them, for the photo view's grid, the filmstrip and the Review panel's tiles on glass (before, four
bands of square clips round the tile left the corner between its box and its curve unshaded). At 100 % the hole's curve
is flattened to `PATH_TESS_TOL` (R1's tolerance) for this one fill and the canvas's 0.25 is put back after it; from 125 %
up the canvas already uses it. Every other shadow is drawn as before. `rect_with_radius_to_path` now builds its path
with `push_rect_with_radius` (the same subpath, added to a given path).
To re-apply: the constant, the helper, and the block before the shadow's `fill_path` in `draw_box_shadow`.

2026-11-22 (the title bar's frame cost): a clip with no area skips its children (`itemrenderer.rs`, `visit_clip`;
`lib.rs`, `hidden_clips`).
An enabled clip whose own logical width or height is zero (or less) admits no pixel under any transform, so
`visit_clip` returns `ContinueRenderingWithoutChildren` for it (and releases a layer cached for it) before anything
else. Slint hides an element (`visible: false`) by standing it in such a clip; upstream built the clip's path, asked
the canvas for its bounds (a path flatten), intersected the scissor to nothing and visited every child under it, on
every frame, for every hidden element of a window: Falcon measures text with hidden `Text` elements (the title bar's
row of folder names alone has three a name). Measured in the title bar's lane (`FALCON_LOOK_TBWAYS`, a debug build,
150 %, 1800 x 1200, 6 rounds of 100 frames a way, alternating): about 0.04 ms a hidden element a frame; the photo
view's frame with "Today" 1.63 to 1.37 ms, the two alternatives' cost over it +0.92 / +0.81 to +0.29 / +0.20 ms
(before the row's digit patterns added eight hidden elements: +0.63 / +0.45), the Library's "Today" 1.43 to 1.11 ms.
Nothing a child does while visited under an empty scissor is needed (it draws nothing; a cached layer's entry is kept
valid by its property tracker, not by a visit; the clip's own size and `clip` are read, so the frame in which it has
area, or the hidden element shows, is asked for and visits the children as before; no backdrop marker inside was
drawn). One difference, in no element of Falcon's (a visibility clip never grows, it turns off): a cached layer whose
content changed while its clip had no area is drawn on the clip's first frame with area instead of while hidden, so in
a clip that grows from zero it settles with the growth (Falcon's layer settling, `layer_for_here`); the first frame
with area and every settled frame are as before. `hidden_clips::take` gives the renderer rows two counts: clips with
no area skipped, and clip paths built for a rectangle with no area (`combine_clip`). Held by the renderer row
`a_clip_with_no_area_skips_its_children_and_opens_exactly` (`native/platform-tests/backdrop.rs`) and the title bar's
`FALCON_LOOK_TBHIDDEN` lane (`native/platform-tests/stage_look_tbways.rs`).
To re-apply: the early return at the top of `visit_clip` (after `geometry`), the count in `combine_clip`, and the
`hidden_clips` module in `lib.rs`.

`Cargo.toml` also sets `[lints.rust] warnings = "allow"`: Cargo does not cap a path dependency's
lints, and this copy's own warnings are not Falcon's to fix (Falcon's lint table covers only its
workspace members). It changes no code. Keep it on a newer version.

2026-11-27 (the Review jump list's zoom, ZOOMFIX): the textures layers let go, kept by exact size.

- `layer_pool.rs` (new): a window's `LayerPool`. A layer (a clip with a radius, an opacity, a cached `Layer`) draws
  its children into a texture of its own size, and Slint reuses that texture only while the size stays the same. The
  jump list's entries change size in every frame of its zoom, so each frame made a colour texture and the stencil
  texture femtovg keeps beside a render-target image, for every entry the zoom touched, and deleted the old pair: a
  quarter of the interface thread's time at 4K (measured 27 November 2026), and the deletion is the graphics kernel's
  free, which waits while photos upload. Now a texture a layer lets go is kept by its exact size, and the next layer
  of that size draws into it (the sizes come back: each entry passes through the sizes its neighbour had a moment
  before). Kept textures not taken again within a second go at the start of a frame, at most two a frame; at most
  32 MB is kept, the oldest going first; the pool is emptied where the caches are cleared and forgotten with the
  canvas. A window at rest draws no frame, so it keeps what its last frames let go until its next one.
- `images.rs`: `Texture::for_layer` (a kept texture of exactly the size, or a new one) and a field that sends a
  layer's texture back to the pool when it is dropped; every other texture is deleted at once, as upstream does.
- `itemrenderer.rs`: `create_layer_target` takes its new texture from `Texture::for_layer`.
- `lib.rs`: the renderer's `layer_pool` beside `layer_cache`, the frame-start trim beside the exact paths' one, the
  pool emptied or forgotten at the cache clears; `layer_textures`, `reset_layer_textures` and `set_layer_pool` (the
  counters and the switch to upstream's way) for Falcon's renderer rows only.

Nothing drawn changes: a kept texture is exactly the size a new one would be, made with the same flags, and a layer
clears its whole texture before drawing, as it does when it redraws into its own texture. A larger texture was not
used: a layer drawn back resampled (its host moving) would read, at its far edge, a cleared texel where an exact
texture repeats its edge texel. Pinned by `native/platform-tests/layer_pool.rs` (frame by frame against upstream's way,
byte for byte). On a newer renderer: put back `layer_pool.rs`, the `pool` field and its drop in `Texture`, and the
three call sites.

2026-12-01 (the lag round, LAG3): one texture for each run-time picture, shared and kept.

- `picture_cache.rs` (new): a window's `PictureCache`. A run-time picture is an image made from pixels in memory
  (`Image::from_rgba8`, `from_rgb8`, `from_rgba8_premultiplied`): every thumbnail, cover and preview Falcon shows.
  Slint gives it no cache key (`ImageCacheKey::Invalid`), so upstream uploaded a texture for each ELEMENT that showed
  it, inside the frame being drawn, and deleted it with the element. An element made again, a row written again and
  a list rebuilt or reopened each uploaded again what was on the card a frame earlier; the same photo in the
  filmstrip, the grid and the Review panel was three textures. Now a window keeps one texture per pixel buffer. The
  key is the buffer's identity (the address of its pixels, its size, its pixel format) with the sampling and the
  tiling the element asks for (texture flags). The entry holds a clone of the buffer: while the entry lives the
  pixels cannot be freed, so no other buffer can get that address, and they cannot be changed in place (a shared
  buffer is copied on write); when the entry goes the buffer goes with it, so a later buffer at the same address
  finds no entry. A texture is in use while an element's cache entry holds it; at the end of a frame the ones no
  element holds become kept, in the order they were let go, and the oldest go while more than `KEEP_BYTES` (24 MiB)
  is kept. Two kinds are not kept. A picture larger than an eighth of the budget (one large picture let go would
  push every small one out). And a picture whose buffer nobody but the cache holds any more: nobody can ask for that
  buffer again, so its texture and its pixels would be held for nothing (the frames of an animated picture that was
  left, a picture the application unpacks into a new buffer for each showing); it goes at the end of the frame in
  which that is first so, kept already or not. So the keep holds no pixels in ordinary memory that the application
  has let go of. Slint's shared buffers count their handles but have no function that says the count and no weak
  handle, so `owners` reads the count where it stands: `SharedPixelBuffer`, `SharedVector` and the vector's header
  are `#[repr(C)]` in i-slint-core 1.17.0 (the layout Slint's C++ interface reads); what is read is checked against
  the buffer's own size, and a header that is not where expected means the picture is kept as any other.
  `release_kept_graphics` lets go of everything kept at once (Falcon's background release and the Mac's
  memory-pressure hold call it every tick they hold, `native/src/memory_pressure.rs`, `shed_work`). Called while a
  frame is being drawn (a rendering callback between the item walk and the flush, where a queued command may name a
  texture only the keep holds), it is done after that frame's flush (`drawing`, `Drawing::flushed`). It deletes
  textures outside a frame, which the wgpu backends allow; the OpenGL backend (compiled here, not used by Falcon)
  would need its context made current first.
- `images.rs`: `Texture::picture_bytes` (a run-time picture's bytes, counted out again in its drop), `on_canvas` and
  `deletable`.
- `itemrenderer.rs`: `draw_image_impl` and `draw_image_direct` ask the window's `PictureCache` first; any image that
  is not a run-time picture goes upstream's way (`TextureCacheKey`, the shared image cache), unchanged.
- `lib.rs`: the renderer's `picture_cache` beside `texture_cache`, its end-of-frame step after the frame's flush, its
  clear at every place the caches are cleared or the canvas replaced; `GraphicsBackend::Renderer: 'static` (a
  window's keep is registered for `release_kept_graphics`). For lag1's recorder, plain statics with one accessor
  each: `pictures_created`, `pictures_created_bytes`, `pictures_shared`, `pictures_kept_bytes`,
  `pictures_live_bytes`. For Falcon's rows only: `set_shared_pictures` (off: upstream's way, a texture for each
  element), `set_picture_keep_bytes`, `set_picture_twin_check` with `pictures_twins` (textures made for pixels that
  were already on the card under another buffer: a call site that copies the same pixels into a new buffer defeats
  the sharing), `kept_graphics_releases`.
- `wgpu.rs`: `FemtoVGWGPURenderer::render_to_texture_with` (for Falcon's rows only): `render_to_texture` with a
  call between the frame's item walk and its flush, where the winit backend's post-render callback runs.

Measured on 1 December 2026 in the real main window drawn offscreen at 3840 x 2160 and 150 %, thumbnails 256 x 170
(170 KiB) and covers 480 x 320 (600 KiB), `FALCON_LOOK_PICTURES=1` (`native/platform-tests/stage_look_pictures.rs`),
textures made in the frames after each step, upstream's way then this way:

| step | upstream's way | shared and kept |
|---|---|---|
| a cold folder's 48 thumbnails land with the grid open (the strip shows 15 of them too) | 60 textures, 10 200 KiB | 45 textures, 7 650 KiB |
| one filmstrip step | 15 textures, 2 550 KiB | 1 texture, 170 KiB (the photo that entered) |
| the step back | 15 textures | 0 |
| one fold in the Folders panel's tree (82 folders) | 23 textures, 3 910 KiB | 3 textures, 510 KiB (the rows that came into view) |
| the Folders panel closed and opened again | 23 textures | 0 |
| the title bar's folder menu, second open (82 folders) | 29 textures, 4 930 KiB | 0 |
| a front page of 100 cards scrolled by one row | 60 textures, 36 000 KiB | 15 textures, 9 000 KiB (the row that entered) |
| scrolled back by that row | 60 textures, 36 000 KiB | 0 |

Graphics memory in the heaviest case (the front page after scrolling): 36 000 KiB of covers in use both ways, plus
24 000 KiB kept (the budget) this way. The budget is 144 thumbnails or 40 covers. Ordinary memory does not grow: a
picture is kept only while the application still holds its buffer. Leaving an animation of six frames leaves 0 of
their bytes kept after the next frame (`shared_pictures.rs`).

Nothing drawn changes: the texture is made by the same call with the same flags from the same pixels
(`Texture::new_from_image`). Pinned by `native/platform-tests/shared_pictures.rs` on Vulkan and on DirectX 12 (every
frame against upstream's way, byte for byte; a buffer freed and a new one at its address, with the row's own
allocator handing the freed block to the next buffer; the keep's budget and order; a picture nobody else holds is
not kept and one the application holds is; a release inside a frame). On a newer renderer: put back
`picture_cache.rs`, the three additions to `Texture`, the two lookups in `itemrenderer.rs`, in `lib.rs` the field,
the end-of-frame step, the clears and the `drawing` pair round the frame, and `render_to_texture_with` in `wgpu.rs`.
Before `owners` is put back, read `SharedPixelBuffer` and `SharedVector` in that version's i-slint-core: it relies
on their layout (the row `a_picture_nobody_else_holds_is_not_kept` fails if the count is not read).

2026-12-01 (the lag round, LAG3): a shadow's blurred shape is kept, so a colour change does not blur it again.

- `shadow_masks.rs` (new): a window's `ShadowMasks`. Upstream makes a shadow's texture in three steps in one
  texture (the shape in white, the blur, the colour laid over it with `SourceIn`) and keeps it with the element
  until something of it changes. The colour is part of it, so a shadow whose colour fades (a tile's shadow under
  the pointer eases back over 120 ms) was drawn and blurred again in every frame of the fade, for every such tile:
  two textures made and deleted and the blur's passes each time. Slint also marks every shadow whose colour reads a
  shared property (`i == root.hot`) for redrawing when that property changes, with the same colour as before. Now
  the blurred shape before its colour (the mask) is kept per geometry: width, height, blur and the four corner radii
  in real pixels. A shadow whose mask is kept copies the mask, texel for texel, into a texture from the layer pool
  and lays its colour over the copy with upstream's own last step. A mask is made and kept when an element's shadow
  is made AGAIN with the geometry it had (the element's cache entry says so: `ItemGraphicsCacheEntry::Shadow`); a
  shadow made for the first time goes upstream's way and keeps nothing, so shadows at rest cost and hold what they
  did. At most `MASK_BYTES` (4 MiB) of masks is kept, the ones used longest ago going first; a mask over a quarter
  of that is never kept, and none is kept when a mask used in the same frame would have to go for it.
  `release_kept_graphics` lets go of them with the kept pictures. A mask is used only at the scale factor it was
  made at: how a rounded shape is cut into straight pieces follows the scale factor (the canvas' settings in
  `lib.rs`), so every mask goes when a frame starts at another one (`ShadowMasks::begin_frame`).
  What the 4 MiB does not count: a shadow drawn from a mask has its own coloured texture, taken from the layer pool
  and given back to it when the shadow goes (upstream deleted a shadow's texture), so it stays within the pool's own
  limit (32 MiB, a texture unused for a second let go) and is not let go by `release_kept_graphics`.
- `itemrenderer.rs`: `draw_box_shadow`'s render closure (the three branches) and `colour_shadow_from_mask`; the
  `Shadow` variant of `ItemGraphicsCacheEntry`, named in `draw_cached_pixmap`'s match beside `ColorizedImage` (a
  shadow's entry is never drawn as a pixmap).
- `lib.rs`: the renderer's `shadow_masks`, cleared where the caches are and asked at each frame's start for the
  scale factor; `shadows_blurred`, `shadows_coloured`, `shadow_masks_kept_bytes` (counters) and `set_shadow_masks`
  (off: upstream's way) for Falcon's rows.

Measured on 1 December 2026 (`native/platform-tests/shadow_masks.rs`, Vulkan and DirectX 12, 100 % and 150 %): a
pointer sweep over a row of 8 tiles, 36 frames: 243 shadow shapes drawn and blurred upstream's way (30.4 a tile), 3
this way (one for each geometry whose colour changed) and 240 coloured from a kept mask; the tiles' masks together
63 KiB at 100 % and 140 KiB at 150 %. The first frame in which a geometry's colour changes costs one more small fill
than upstream's (the copy); every later one loses the blur.

Nothing drawn changes: the copy is one texel on one texel, and the colour step is upstream's. Pinned by that file's
rows (every frame of the sweep against upstream's way, byte for byte, with uneven corners, both offsets, the two
outside-only shadows and sizes that are no whole number of real pixels; the budget; a large shadow keeps none; the
same shadow in real pixels at 200 % after a fade at 100 %; a release inside the frame that makes the masks), by
the 106 reference frames and by the lanes drawn both ways (`FALCON_LOOK_UPSTREAM_TEXTURES=1`). On a newer renderer:
put back `shadow_masks.rs`, the `Shadow` variant (with its arm in `draw_cached_pixmap`), the two early branches in
`draw_box_shadow` and `colour_shadow_from_mask`, and in `lib.rs` the field, its clears and its `begin_frame`.

2026-12-01 (first-use work). `backdrop.rs`: `warm_pipelines(window, keys)` returns femtovg's `WarmJob` for the
window's own renderer (`femtovg::Canvas::warm_pipelines`, see femtovg's `FALCON-CHANGES.md` of the same day), found
through the existing `WINDOW_CANVASES` lookup; None while the canvas is being drawn to. Falcon's `first_use.rs` calls
it once, when its work done ahead starts.

2026-12-02 (first-use work, the reviews' fix). `backdrop.rs`: `presented_pictures()`, the count of pictures this
process's renderers have presented, raised in `lib.rs` right after `present_surface` returns (one relaxed add per
picture). A picture whose buffers were refused is retried later and not counted. Falcon starts its work done ahead
only after a picture has reached the screen: the rendering notifier's `AfterRendering` runs before the refusal check
and before the present, so it cannot say that by itself. Nothing else changes.

2026-12-02 (WAKEFIX, Codex review 121). `lib.rs`: the hidden module `before_draw`. `before_draw::set(Some(f))` names
a function that every draw on this thread runs first, given the window being drawn: in
`internal_render_with_post_callback`, after the skip while
memory is refused and before the frame trace's render scope, the surface's acquire and `WindowInner::draw_contents`
(where Slint makes the item tree and runs the pending `changed` handlers, before it tells the rendering notifier
`BeforeRendering`). Falcon runs there the tick an input woke from rest (after letting Slint make what the input
opened, through `WindowInner::ensure_tree_instantiated`, the call `draw_contents` starts with), so what that tick
writes, also what a `changed` handler applies, is in the same picture; from the `BeforeRendering` notification it
missed what goes through a handler. Every draw reaches the call: the winit adapter's draw (Windows, and the Mac display link) and
`render_to_texture`. Unset (the start) it is one thread-local read per draw and nothing else; nothing drawn changes.
On a newer renderer: put back the module and its one call.

**Practice frame metadata.** A texture-backed renderer can opt into reporting the practice target's
format and copy capability before BeforeRendering, as the native renderer does for its swapchain.
The renderer can record submissions while a frame is sampled. Falcon removed the old glass quality
transition capture and overlay when it removed the automatic level selection.

2026-12-18 (opaque Windows fullscreen). `wgpu.rs` and `wgpu/fullscreen.rs` (new). A Windows
Vulkan window using per-pixel transparency can present the same scene on an opaque child.
On the tested driver, configuring the original window as opaque permanently removed its
premultiplied alpha mode. The renderer keeps the adapter to check the new target against
the original format, usage and present mode. It drops any held retry frame before switching
surfaces, keeps the displayed surface until a real present and recreates the original window's
surface on exit. The device, queue, canvas and caches stay in place. Reapply the module and
the Windows hooks in the backend, surface setup, resize, present and teardown together with
the winit backend's `falcon_fullscreen.rs`.
