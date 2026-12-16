# Falcon changes to FemtoVG 0.25.1

Source: the published femtovg 0.25.1 crate, licensed under MIT OR Apache-2.0.
The original licence files and source notices are retained.

Each entry says what the change is, why it is there, and what to put back on a newer FemtoVG. Every
changed place in the source carries a comment that starts `Falcon patch`.

2026-10-04, rewritten 2026-11-18 (the laptop's small fixes): the wgpu renderer never prunes its pipeline cache
(`src/renderer/wgpu.rs`).
Upstream's `render` ends every flush by dropping each cached render pipeline that flush did not use
(`retain` on an `accessed` flag). Slint's rendering notifier makes a clear-only flush before the scene, so
the scene's pipelines were compiled again every frame (https://github.com/slint-ui/slint/issues/12030;
Falcon's first patch, 4 October, skipped clear-only flushes, and from 12 November mid-frame flushes too). Even
then a frame's last flush dropped every pipeline that frame had not drawn with, so a hover, a menu or a panel
that came back compiled its pipelines again inside a frame: on a slow driver a hitch each time (the owner's
laptop, an Intel integrated GPU on Vulkan). Now a pipeline, once compiled, lives as long as the renderer: no
`retain`, no `accessed` flag, no `clear_only` test. The cache is bounded: its key (`PipelineState`) is the
shader type, whether a glyph texture is bound, whether the target is a texture, the colour target (its format
and the blend of the composite operation), the topology, the cull mode and the stencil state, and each kind of
draw fixes most of them, so an app reaches a few dozen keys at most. A hidden
`WGPURenderer::pipelines_compiled()` counts the pipelines compiled in the process, for Falcon's rows
(`native/platform-tests/backdrop.rs`). It does not retain photo textures, change shaders or alter rendering
order; what is drawn is unchanged (Falcon's 106 reference frames byte for byte).
To re-apply: remove the `retain` at the end of `render` and the `accessed` field of `CachedPipeline` (and its
two uses in `update_renderpass`), and add the counter (the static `PIPELINES_COMPILED`, its `fetch_add` where a
pipeline is materialized, and `pipelines_compiled`). On a newer FemtoVG, check whether its cache is still pruned
per flush before dropping this.

2026-11-12 (Falcon's glass trial, stage 5a): `Canvas::flush_partial_to_output`, a flush in the middle of a
frame that renders exactly as `flush_to_output` does but leaves the per-frame caches alone (gradient textures
are not released, the ephemeral glyph atlas is kept; they age on the frame's last flush; since 18 November the
wgpu renderer's vertex buffer also goes on from where the partial flush stopped, `PARTIAL_FLUSH`), and
`Canvas::pending_bounds`, where the commands recorded since the last flush can draw. Both serve the patched
Slint renderer's backdrop hook (`vendor/i-slint-renderer-femtovg/FALCON-CHANGES.md`). Neither is called when
the hook is unused. (A partial flush once also kept the pipeline cache from ageing; the cache is never pruned
now, see the 2026-10-04 entry.)

2026-11-14: stop creating GPU binding objects for every draw call (wgpu renderer,
`src/renderer/wgpu.rs` and the new `src/renderer/wgpu/binding_cache.rs`).
FemtoVG 0.25.1 made a uniform buffer, two samplers, two texture views and a bind
group for almost every draw call: about 8,000 bind groups and 33,000 other objects
a frame for a 500-tile grid, most of the interface thread's frame time. Now:
- samplers are kept per filter/repeat combination (8 at most);
- each image keeps its default texture view, made when it is allocated or imported;
- a flush's fragment uniforms go into one shared buffer, bound with a dynamic
  offset (stride: the record rounded up to `min_uniform_buffer_offset_alignment`),
  each flush into its own range of it (since 18 November, see the fewer-passes
  entry; until then through a per-flush staging buffer copied to its start), so
  a command buffer submitted after a later flush still reads its own records;
- bind groups are kept per (image, glyph image) pair until either image goes:
  at once when it is deleted, at the next deletion or flush when it is replaced
  by `realloc`; a grown uniform buffer starts a new set;
- viewport bind groups and stencil views are kept too.
Shaders, blending, render order, the image flags' effect and the pipeline
cache are unchanged. Output was identical byte for byte to the
original renderer in Falcon's drawing tests (a scene through every command type on
Vulkan and DirectX 12, and the grid test program's snapshots). Upstream FemtoVG made
the same kind of change in 0.27.0; Slint 1.17 pins 0.25.x. The bookkeeping logic has
CPU tests in Falcon's native test binary. Metal execution remains a separate
platform check.

2026-11-16 (Falcon's rendering round, A10 R1): the shapes' anti-alias fringe apart from `dpi`
(`src/lib.rs`, `src/renderer/params.rs`).
`set_size(w, h, dpi)` sets the anti-alias fringe of filled and stroked paths to `1 / dpi` and
the curve tolerance to `0.25 / dpi`, which is one screen pixel only for a canvas scaled by
`dpi`. Slint draws in screen pixels on an unscaled canvas and passes the scale factor rounded
up (2 at 125 to 200 %), so without this every shape's edge ramps over half a pixel: hard steps
on curves, round ends that look square. `Canvas::set_path_antialias(fringe_width, tess_tol)` sets
the two for paths until the next `set_size`; the scissor's soft edge keeps `1 / dpi` (a new
`scissor_fringe` field, applied by `Params::with_scissor_fringe` to the fill and stroke
parameters), and text and `dpi` are untouched. Without a call nothing changes. Re-apply:
the field, the setter, the four `.with_scissor_fringe(...)` calls in `fill_path_internal`
and `stroke_path_internal`, and the helper in `params.rs`.

2026-11-16 (Falcon's rendering round, A10 R2): rounded rectangles by their exact coverage
(`src/lib.rs`, `src/renderer.rs`, `src/renderer/params.rs`, `src/renderer/wgpu.rs`,
`src/renderer/wgpu/shader.wgsl`).
New Why: the path route insets a bordered rectangle's outline by half the border and ramps its edge
by the fringe, so a rounded rectangle's edge pixels are 0.05 to 0.11 from their exact coverage
and a bordered switch is drawn narrower than asked (the measurements are in the Slint renderer's
entry for R2, `vendor/i-slint-renderer-femtovg/FALCON-CHANGES.md`).
`Canvas::fill_rounded_rect_exact(x, y, w, h, radii, border_width, fill, border) -> bool`:
one quad (the rectangle grown by a pixel) drawn with a new shader type `RoundRect` (10). Per
pixel the shader takes the rounded rectangle's distance (four radii; a radius under half a
pixel is a square corner, the product of its two edges' coverages) and the edge's normal, and
computes the exact share of a one-pixel square on the inner side of the edge's tangent line
(linear in the middle, quadratic near the ends): exact for straight edges at any angle, within
a few thousandths on arcs. The border is CSS's (inside the edge, inner radii less its width):
fill * inner + (border over fill) * (outer - inner), so an opaque border of the fill's colour
leaves no seam. The radii ride in the fragment record's last vec4 (offset 208), which upstream
allocates and leaves unused (14 vec4s), so the record's size and every other field are unchanged.
Returns false (draws nothing) when the transform is not a translation with a uniform positive
scale. The OpenGL renderer has no such shader type (Falcon draws with wgpu only).
Re-apply: `ShaderType::RoundRect` (10) in `renderer.rs`; `Params::rrect_radii` in `params.rs`;
the method in `lib.rs` (it ends with the same `.with_scissor_fringe(...)` call as R1's four);
`set_rrect_radii` and its call in `wgpu.rs`; in `shader.wgsl` the radii field, the constant
`SHADER_TYPE_RoundRect` and its `case`.

2026-11-17 (Falcon's rendering round, A10 R3): the glyphs' rasteriser handed to the caller (`src/lib.rs`).
`pub use swash::zeno` (with the `swash` feature): the area-coverage rasteriser the glyph pictures are
made with, so that Falcon's Slint renderer can draw small paths the way letters are drawn (its
`exact_paths.rs`) without a second copy of the crate. Nothing in femtovg's own drawing changes.
To re-apply: the one `pub use` line after `pub use text::TextContext;`.

2026-11-17 (Falcon's rendering round, A10 step 8, B): the blur filter's whole bell (`src/renderer/wgpu.rs`,
`src/renderer/wgpu/shader.wgsl`).
Upstream's `GaussianBlur` filter cuts the bell at 1.5 sigma with at most 11 taps a side and counts the taps from a
sigma capped at 8 (a GLES 2 limit that wgpu does not have), so a blur ends abruptly at about 1.2 sigma and its two
passes give squarish corners. `gaussian_blur_filter` now hands the shader the whole sigma, and
`renderFilteredImage` takes its taps out to 3 sigma (ceil(3 sigma) + 1), at most 96 a side. Its one user is
Falcon's Slint renderer's box shadow (`draw_box_shadow`, see `vendor/i-slint-renderer-femtovg/FALCON-CHANGES.md`):
a 12 px shadow now reads 1 to 2 levels of 255 from the Gaussian its blur asks for at 100 to 200 % (upstream 16 to
43). The cost was not measurable (a shadow's texture is blurred once and kept). The OpenGL renderer is not
changed. The owner's pick, 17 November 2026.
To re-apply: in `gaussian_blur_filter`, `blur_params.image_blur_filter_sigma = sigma;` for upstream's
`sigma.min(8.)`; in `shader.wgsl`'s `renderFilteredImage`, `sampleCount` = `ceil(3.0 * sigma) + 1.0` and
`sampleLimit` = 96 for upstream's `ceil(1.5 * sigma)` and the loop's bound 12.

2026-11-18 (the lost-device fix, from the crash on the owner's laptop): no buffer of the wgpu renderer is mapped
(`src/renderer/wgpu.rs`).
On the laptop the driver answered "out of memory" to one request; wgpu then marks the whole device lost, and the
frame being drawn reached `render`, which made its vertex buffer with `create_buffer_init`. That buffer is mapped
at creation; on a lost device it is invalid, and wgpu's `get_mapped_range` PANICS on it (it does not report the
error to the uncaptured-error handler), so the app ended before it could show its restart prompt. The fragment
uniforms' per-flush staging buffer (`mapped_at_creation: true`) and the viewport uniform (`create_buffer_init`)
had the same flaw. Now:
- the vertices go to ONE kept buffer (`VertexBuffer`), made unmapped and written with `queue.write_buffer`. Each
  flush of a frame writes its own range, one after the other (a frame has several flushes since the backdrop
  cut, and a flush's command buffer may be submitted after a later flush has written: a write lands at the next
  submit); the frame's last flush sends the next frame back to the start. A flush that does not fit makes a
  buffer twice as large (at least 256 KiB, at least the flush) and starts at its start; the old buffer lives on
  inside wgpu while a command buffer encoded with it does. A refusal drops the buffer and resets its write offset;
- the fragment uniforms are written with `queue.write_buffer` (since the fewer-passes change, straight into the flush's
  own range of the kept uniform buffer: no staging buffer and no copy);
- the viewport uniform is made unmapped and written with `queue.write_buffer`.
Falcon patch: when creation on a lost device refuses a buffer, the renderer skips that flush and signals a frame retry. The device-lost callback reports the loss to Falcon.
What is drawn is unchanged: the same vertices and uniforms reach the same draws (Falcon's 106 reference frames
byte for byte; rows in `native/platform-tests/backdrop.rs`: a flush after `device.destroy()`, two flushes of one
frame encoded before either is submitted, a frame that grows the buffer).
To re-apply: the `VertexBuffer` struct and its `write` / `end_frame`, the `vertices` field, the frame-end cursor resets
in `render`, the uniforms' `write_buffer` (see the fewer-passes entry), the
`queue` field and parameter of `RenderPassBuilder` (and of `viewport_bind_group` / `create_viewport_bind_group`),
and the vertex range in `begin_pass` (upstream's `recreate_render_pass`). On a newer femtovg, look for any buffer
its wgpu renderer still maps (`create_buffer_init`, `mapped_at_creation: true`) before dropping this.

2026-11-18 (the glass log's every part, from the laptop's frames whose parts added up to a third of their time): an
optional source of GPU timestamp writes for the wgpu renderer's render passes (`src/renderer/wgpu.rs`,
`src/renderer.rs`).
Falcon's glass log times every part of a frame on the GPU; this renderer's own drawing (the photo, text, rectangles,
layers) had no timestamp. Each WGPU canvas exposes its own source slot (`pass_timestamp_target`, `PassTimestampTarget::set`).
The window being measured owns the slot, so its pre-frame clear and later passes reach the same source, even when
another window renders on this thread between frames. The main window’s query set belongs to its own device.
`encode_commands` borrows the slot once per non-empty flush and calls `flush` when a source is installed. The pass
builder borrows that source for the flush. At each actual pass, one option check selects its stamps and statistics.
With Diagnostic logging off there is no lookup by window, device or thread per pass. No draw, pass or submit is added.
To re-apply: the trait, the renderer’s slot and canvas accessor, the source borrow in `encode_commands` and
`RenderPassBuilder`, its `pass` call and `timestamp_writes` in `begin_pass`, and the exports in `src/renderer.rs`.

2026-11-18 (fewer render passes, the second laptop build): hidden counters of what the wgpu renderer makes
(`src/renderer/wgpu.rs`, `src/renderer.rs`).
`WGPURenderer::render_counts()` returns a `RenderCounts`: the flushes with commands, the render passes begun, the
device buffers made while drawing (a kept vertex or uniform buffer grown, a viewport uniform for a new target size;
until the fewer-passes change also a uniform staging buffer per flush),
the buffer copies recorded (always 0 now: the renderer records no copy since the fewer-passes change, so there is no
counter behind it; the field stays for the rows that pin no copy), and the views of a render output's texture made
(`WGPURenderOutput::from(&wgpu::Texture)`).
Each of the others is one relaxed atomic add where the thing is made, for Falcon's rows (`native/platform-tests/backdrop.rs`,
`stage_look_passes.rs`); hidden from the docs, not part of femtovg's API. Nothing drawn changes.
To re-apply: `RenderCounts`, the `counts` module and the `counts::add` calls (in `From<&wgpu::Texture>`, `render`,
the two buffer growths, the viewport uniform and the pass begin), `render_counts`, and the `pub use` in
`src/renderer.rs`.

2026-11-18 (fewer render passes, the second laptop build): no render pass is begun until something is drawn into it
(`src/renderer/wgpu.rs`, `RenderPassBuilder`).
Upstream's `render` began a pass on the screen before its first command, and every target switch began a pass at
once (`recreate_render_pass`), also when the next command switched again: an empty pass (two raw command buffers
inside wgpu-core's `finish`, a barrier, and a load and a store of the whole target). Such passes came at the start of
a flush whose first command switches to an image (a layer drawn again right after a mid-frame flush) and after every
blur (`gaussian_blur_filter` goes back to the previous target, and a drop shadow then switches to the blurred image at
once). Now the setters only record the target (view, stencil view, viewport, load op) as `pending`; the pass is begun
by the first draw or clear that needs it (`ensure_pass`, called by `update_renderpass` and `draw`), with the same
state as before (the vertex range, the viewport, the viewport's bind group, nothing bound at group 1). Leaving a
target (`leave_target`, at every switch and at the flush's end) ends its pass; a pending pass asked to CLEAR that
received no draw is begun and ended there, so the clear still happens (femtovg records none today: the blur's two
clearing passes are drawn into at once); a pending pass that loads and received no draw is never begun. The optional
timestamp source is asked only for a pass really begun, and is still told of every flush with commands.
Nothing drawn changes (Falcon's 106 reference frames byte for byte). Rows in `native/platform-tests/backdrop.rs`: a
flush that begins on an image costs 2 passes, not 3; a drop shadow drawn again 5, not 7, and its blurred image is
still cleared under junk; and the pinned counts of `stage_look_passes.rs` (one pass fewer in every frame there).
To re-apply: the `pending` field, `leave_target`, `ensure_pass` and `begin_pass` (upstream's `recreate_render_pass`
with its load op taken from `pending`), the setters' first and last lines, the `ensure_pass` calls in `draw` and
`update_renderpass`, and `leave_target` before the builder is dropped at the end of `render`.

2026-11-18 (fewer render passes, the second laptop build): a flush's uniform records in their own range of the kept
uniform buffer (`src/renderer/wgpu.rs`, `BindingCache::reserve_uniforms`).
Each flush made a device buffer "Fragment Uniform Staging", wrote its records there with `queue.write_buffer` and
recorded a `copy_buffer_to_buffer` into the uniform buffer's start ahead of its passes: a buffer made and dropped per
flush, and one more raw command buffer (the copy runs outside a pass). The copy existed so that a command buffer
submitted after a later flush still reads its own records (each flush's copy ran in its own command buffer, in queue
order). Now the records go straight into THEIR OWN RANGE of the kept uniform buffer, exactly as the kept vertex
buffer's (`VertexBuffer`): `reserve_uniforms` returns where the flush's range starts (room for the counted upper bound
of its records; a multiple of the stride, so of the dynamic-offset alignment), every draw's dynamic offset is that base
plus the record's place, the records are written there once recorded (they land at the next submit, before this
command buffer runs), the next flush of the frame writes after them, and the frame's last flush sends the next frame
back to the start. That keeps the promise the copy kept: no later flush of the frame writes a range an earlier one
reads, and the contract the vertex buffer already has (a frame's command buffers are submitted before the next
frame's first flush; Slint submits each flush at once) covers the return to the start. A flush that does not fit
makes a buffer at least twice as large and starts at its start; every cached bind group binds the old buffer, so they
are dropped with it, and the old buffer lives on inside wgpu while a command buffer encoded with it does, holding the
records written there. Nothing drawn changes (Falcon's 106 reference frames byte for byte). Rows in
`native/platform-tests/backdrop.rs`: three flushes of a frame encoded before any is submitted each read their own
records, in that frame and the next, with no buffer made and no copy recorded from the second frame on (3 and 3 a
frame before); a frame over the buffer grows it and draws right, also for a flush encoded before the growth.
To re-apply: the `uniform_offset` field, `reserve_uniforms` (upstream's `ensure_uniform_capacity` with the offset) and
`end_frame_uniforms`, the `uniform_base` of `CommandToPipelineAndBindGroupMapper` added in `update_renderpass`, and in
`render` the reservation, the `write_buffer` into the range after the commands, the offset's advance and its reset at
the frame's end (also in the early return); remove the staging buffer, its copy and its `write_buffer`.

2026-11-18 (fewer render passes, the second laptop build): a flush's offscreen blocks are recorded ahead of its screen
draws, so its screen draws share one render pass (`src/renderer/wgpu.rs`, `offscreen_first`).
Upstream records a flush's commands as they came, so a layer drawn again in the middle of the screen's drawing costs
two passes: into its texture, and a new screen pass to go on. Screen draws write only the screen, so within ONE
`render` call the offscreen work can go first. `offscreen_first` orders the commands: an offscreen block is the whole
stretch from a switch to an image up to the switch back to the screen that ends it (a layer inside a layer stays
inside its block, in its order), or a blur recorded on the screen; the blocks go first, in their order, then the
screen draws, in theirs. THE RULE THAT KEEPS IT EXACT: a screen draw reads images (its `image`, which is also a
gradient's texture, and its `glyph_texture`); a block that writes an image (each image it switches to, a blur's
`target_image`) which an earlier screen draw of the same stretch reads cuts the flush there: what came before goes out
as blocks then screen draws, and a new stretch begins. The stretch's reads are kept once each (`Plan::read`: a text run
reads one glyph page thousands of times, and every block looked through them all; only membership decides a cut, so
the order is the same). Nothing moves across a `render` call (the glass reads the frame
between flushes). Every command is recorded as before (its load op, the clears inside layers, each target's stencil,
the vertex and uniform ranges, and after each switch the state a pass begins with), so each draw lands on its target
as it did, in the same order there; a screen draw after a block that never went back to the screen (a flush ending
inside one) switches back first. A layer drawn again then costs one pass, and a flush one screen pass per stretch.
`WGPURenderer::set_offscreen_first(false)` (hidden, not femtovg API) records the commands as they came; only Falcon's
row calls it, to compare the two orders; the app never does.
Nothing drawn changes (Falcon's 106 reference frames byte for byte, the EDGE lane, the big-panel lanes, the Library
alone). The row `a_flush_draws_its_offscreen_blocks_first_and_its_screen_in_one_pass`
(`native/platform-tests/backdrop.rs`) drives one flush with two layers drawn again between screen draws, a nested
layer, a screen draw that reads a layer a later block writes (the cut), a drop shadow and a blur recorded on the
screen: byte for byte the target of the order recorded, in 14 passes instead of 19.
To re-apply: `OFFSCREEN_FIRST`, `offscreen_first` (with `Plan::read`) and `set_offscreen_first`; in `render`, the
`order`, the commands taken by index, and the switch back to the screen before a screen draw.

2026-11-18 (the laptop log, the second laptop build's job 3): the wgpu renderer's per-flush command encoder carries a
label, `falcon-ui-flush` (`src/renderer/wgpu.rs`, `render`).
The owner's laptop lost its graphics device to an "out of memory" raised inside a flush's `encoder.finish()`, and wgpu's
error named only an unlabelled encoder. With the label, the app log's out-of-memory line (which carries the error's
whole text) names the UI renderer's flush. A label changes nothing drawn or allocated. To re-apply: the descriptor's
`label: Some("falcon-ui-flush")` in `render`'s `create_command_encoder`, in place of `CommandEncoderDescriptor::default()`.

2026-11-18 (the laptop log, the second laptop build's job 3): what each render pass drew, told to the optional timestamp
source when the pass ends (`src/renderer/wgpu.rs`; `PassInfo`, `PASS_KINDS`, `PassTimestamps::pass_ended`).
The laptop's frames spent 13 to 14.5 ms in this renderer's passes, of which reading explained about 4; the log now says
what the slowest passes drew. While a source is set (`PassTimestampTarget::set`; none: nothing below runs beyond one branch
per draw on a field that is None), `begin_pass` starts a `PassStats` with the target (the screen or an image), its
size and the load op; `update_renderpass` notes the draws' kind (the shader type) and whether the stencil test is on;
`draw` counts the draw, its kind, a stencil draw, its vertices, and the pixels its vertices' bounding box covers,
clipped to the target and active hardware scissor (a walk over that draw's vertices); and `end_pass` (now the one place a pass ends: `leave_target`
and `begin_pass` call it) hands the record to `PassTimestamps::pass_ended`, a provided method that does nothing by
default. The source's `pass` is asked as before (one option check per pass decides both). Nothing drawn changes. Row:
`the_renderers_passes_say_what_they_drew_only_with_a_source` (`native/platform-tests/backdrop.rs`): a layer's pass and
the screen's, with their sizes, load ops, draws, kinds, vertices and covered pixels (a full-target quad covers the
target, a quad half outside covers half), a blur's passes with their clear, and nothing told without a source.
To re-apply: `PassInfo`, `PASS_KINDS`, `pass_kind`, `PassStats`, the trait's `pass_ended`, the
`pub use` in `src/renderer.rs`; in `RenderPassBuilder` the `verts` and `stats` fields (and `render` passing `verts`),
`end_pass`, the stats begun in `begin_pass`, the note in `draw`, and the kind noted in `update_renderpass`.

2026-11-18 (laptop renderer recovery). `checked_buffer` creates each drawing buffer outside an error
scope so the application receives the native OOM signal. A scoped zero-byte queue write tests its handle
without allocating staging memory. Only validated vertex buffers, uniform buffers and viewport bind groups
enter their caches. A refused replacement clears the corresponding capacity, offset and dependent groups.
`encode_commands` stops before using a refused handle. If earlier passes in this flush have already
reserved timestamps, it finishes the valid prefix with its own uniforms so those writes still execute.
The canvas latches any refusal across the frame's flushes until Slint consumes it, when any partially drawn glyph sheet is cleared. Browser WebGPU keeps
its asynchronous upstream buffer path; the synchronous validation probe is for native wgpu-core.

2026-11-18 (draws cut to their clip). FemtoVG's scissor is a mask in the fragment shader. Without a
hardware scissor the GPU shades the draw's whole geometry, including four window-sized quads for the
four corner backgrounds. In `src/renderer/wgpu.rs`, `command_scissor` bounds the support of
the final WGSL scissor mask in canvas coordinates, including its soft fringe. For an axis-aligned mask it
rounds the bounds out to whole target pixels. With additive blending, an empty source changes nothing
when both destination factors evaluate to one: One, OneMinusSrcAlpha or OneMinusSrcColor. Of the named
operations these are SourceOver, Atop, DestinationOver, DestinationOut, Lighter and Xor. Other blends
keep shading the full draw. The two conic-gradient shaders return before the mask. They, plain copies,
clears, filters and rotated masks keep their original path. A compound fill or stroke uses the colour
step's one rectangle throughout its stencil, fringe, cover and reset. The pass builder binds it only on
a change, flips its Y bounds on image targets, and starts each target without inherited pass state.
A flush with no clipped draws issues no hardware scissor command. The first unclipped command after a
clipped one restores the full target once. The shader, draw sequence, pipelines and passes stay the same. Diagnostic draw boxes intersect the same rectangle in canvas coordinates.
`WGPURenderer::set_hardware_scissor(false)` selects the shader-only reference for Falcon's offscreen rows.

2026-12-01 (first-use work: fewer pipelines, and pipelines prepared ahead). Two changes in `src/renderer/wgpu.rs`
and one new file, `src/renderer/wgpu/warm.rs`.

1. The pipeline key is what the pipeline is made from. Upstream's `PipelineState` also held the draw's shader type
   and whether it reads a glyph page; `materialize` reads neither (one fragment shader picks its branch from a
   uniform, and the bind group layout is the same with or without a glyph page), so every shader type, with and
   without text, compiled its own copy of the same pipeline inside the picture that first drew it. The two fields
   are gone from the key. Same pixels (the pipelines are the ones made before, each once). Measured on the real main
   window, 4K at 150 %, walking every menu, panel, dialog, hover, the Library and a front page: 20 pipelines
   compiled in the legacy look and 23 to 26 in the new glass before, 15 after (in one walk; across walks 21, because
   which surface first meets a stroke or a concave shape varies by run); in the window's first picture 16 to 17
   before, 9 after.
2. Pipelines prepared ahead of their first picture. `Canvas::warm_pipelines(&[WarmKey])` returns a `WarmJob` for the
   keys the renderer has not compiled; the caller runs it on a thread of its own, one pipeline a `step`. The
   renderer takes the finished ones into its cache at the start of its next flush (`warm::Shared::take_into`: a swap
   of a flag when there is nothing). A draw that misses the cache asks the job first (`Shared::claim`): a finished
   pipeline is used; a key still on the job's list leaves the list and is compiled by the draw, as before; only the
   key the job is compiling at that moment is compiled by both (the draw never waits; counted by
   `WGPURenderer::pipelines_raced`). A `WarmKey` names a kind of draw (`WarmDraw`: plain triangles or strips, the
   clear, the three passes of a stroke through the stencil, the three of a concave fill), where it goes
   (`WarmTarget`: the screen in the format last drawn to, an RGBA image, a blur's first pass) and the composite
   operation; `WarmKey::state` builds the same `PipelineState` the draw functions build. A key that no longer
   matches its draw function is simply never used: the caller's guard (Falcon's first-use lane) then sees the draw
   compile its own.

Hidden counters for Falcon's rows and its lag recorder, none part of femtovg's API: `pipeline_compile_nanos` and
`pipelines_compiled_keys` (the time and the keys of the compiles `pipelines_compiled` counts, which stay "compiled
by a draw, inside a picture"), `pipelines_prepared`, `pipeline_prepare_nanos`, `pipelines_raced`. `blend_of` is
`blend_state`'s body, shared with `WarmKey::state`. `src/renderer.rs` exports `WarmDraw`, `WarmJob`, `WarmKey` and
`WarmTarget`. On a newer femtovg: check that its key still holds only what its pipeline descriptor reads, put back
`warm.rs`, the two fields of the renderer (`warm`, `screen_format`), the `take_into` at the start of
`encode_commands` and the `claim` in `update_renderpass`.

`Cargo.toml` also sets `[lints.rust] warnings = "allow"`: Cargo does not cap a path dependency's
lints, and this copy's own warnings are not Falcon's to fix (Falcon's lint table covers only its
workspace members). It changes no code. Keep it on a newer version.
