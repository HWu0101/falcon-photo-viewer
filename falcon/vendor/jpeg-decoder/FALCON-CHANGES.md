# Falcon changes to jpeg-decoder 0.3.2

Falcon vendors the 17 Rust source files from the published upstream crate, its README and
both original licence notices. The local Cargo manifest retains the upstream package
information, runtime dependency and features. Its upstream-only test and benchmark targets
and development dependencies are omitted. The manifest declares the upstream `asmjs` target
name to Cargo's configuration checker so its portable worker branches remain intact.
Upstream source and history are available at
[image-rs/jpeg-decoder](https://github.com/image-rs/jpeg-decoder).

* `src/allocation.rs` reserves before growing picture and marker buffers. Size overflow and
  reservation failure return an I/O out-of-memory error, which Falcon's JPEG selectors already
  recognise. The optional `allocation-test-probe` feature exercises these reservations and
  both worker choices from the consuming crate's tests.
* `src/parser.rs`, `src/huffman.rs` and `src/decoder.rs` use fallible storage for marker payloads,
  Huffman data, retained ICC markers and profile assembly. Comments are skipped on the reader.
  `try_icc_profile` distinguishes a failed reservation from a missing or invalid profile.
* `src/decoder.rs` and its thumbnail and lossless modules reserve ordinary and compact
  coefficients, MCU rows, lossless differences, component planes and packed samples before use.
  The immediate and Rayon workers reserve each IDCT plane, including the secondary scale.
  Unfinished progressive scans hand off at most eight rows per batch. Without Rayon the
  component worker receives a preallocated plane and queues at most one waiting message.
* `src/upsampler.rs` and the workers reuse fallibly allocated row buffers for colour conversion,
  one set for the serial pass or one per parallel fold. In `src/worker/rayon.rs` the inverse DCT
  writes directly into each component plane using its row stride, as in the immediate worker.
  For the parallel pass, `src/allocation.rs` requests zeroed packed output from the global
  allocator so the calling thread need not clear the whole image first. It checks the layout
  and returns the same memory error on a null allocation. The serial pass and the
  `platform_independent` build keep the checked vector reservation and fill.

The Library can ask for a 256 px thumbnail and a larger version of the same embedded camera
JPEG during one visit. The two outputs can need different inverse DCT sizes. Both use the
same Huffman-decoded coefficients.

For sequential JPEGs, a synchronous IDCT worker returns the completed component row to
the scan reader. The reader clears and reuses that buffer for the next MCU row. A worker
that sends a row to another thread keeps it, so the reader allocates a replacement there.
This avoids repeated medium-sized heap allocations and frees during preview decoding
when the photo view holds thousands of thumbnails. The coefficient values, DCT scaling,
secondary output and progressive scan storage follow their existing paths.

* `src/decoder.rs` adds the opt-in `Decoder::decode_with_secondary` operation. The selected
  primary scale and a requested smaller scale each use upstream's component sizing, IDCT,
  upsampling and colour conversion. A scan's component index maps its rows back to the correct
  output plane. The additional output accepts sequential 8-bit DCT only.
* `src/worker/immediate.rs` can process a borrowed coefficient row. This lets the smaller
  IDCT run before ownership of the row passes to the ordinary worker for the larger IDCT.
* `src/worker/mod.rs` exposes that immediate worker within the crate.
* `src/decoder.rs`, `src/parser.rs` and `src/huffman.rs` support an opt-in 10-bit AC
  coefficient lookup for finished-file previews. It combines the Huffman code and the
  coefficient bits in one step when both fit. Each AC table uses a bounded 4 KiB heap
  allocation. Code ranges are checked before filling them. The ordinary 8-bit tables and
  long-code fallback remain available for every default decoder.
* `src/huffman.rs` marks `HuffmanDecoder::decode_fast_ac` `#[inline(always)]`. Inside Falcon's
  preview path the compiler otherwise leaves this AC lookup as a separate call, made once per AC
  symbol. The tables, the arithmetic, the marker checks and the output are unchanged.
* `src/decoder/thumbnail.rs`, `src/decoder.rs` and `src/huffman.rs` add compact
  progressive decoding for a main-image thumbnail after preview selection. It is opt-in
  through `try_decode_progressive_thumbnail` after scaling, and requires the actual
  1x1 IDCT on every component. Its storage lives inside that request. The ordinary
  parser and bit reader validate all scans. DC values and AC significance masks replace
  the full coefficient planes. Compact initial scans use the same Huffman reader
  and record which AC positions are significant. Ordinary decoding keeps its
  original initial-block loop and decoder layout. Refinements on the compact
  path consume the correction bits for the significant positions. Unusual
  scan scripts can make Falcon rewind the same source and use ordinary coefficients.
  A memory refusal ends the request before this retry. Colour conversion, upsampling and IDCT use the same
  worker as an independent standard decode.

The Falcon reader limits combined work to suitable bounded JPEG ranges and a total of
three mebipixels across both scaled outputs. Single-size embedded previews use the single-output decoder.
The Falcon regression `paired_preview_matches_both_independent_sizes_and_keeps_early_soft`
compares both displayed sizes with independent reads and counts the compressed bytes read.

For a progressive JPEG, `src/decoder.rs` offers a temporary eighth-size picture after the
initial DC scans cover every component. Both regular and compact reads use the same
one-sample inverse transform in `src/idct.rs` and normal colour conversion. The callback
can decline before allocating the component planes. It leaves the scan reader and
coefficients in place for the requested picture.

Falcon can stop decoding a JPEG when its result is no longer needed.

* `src/decoder.rs` adds the opt-in `Decoder::set_stop_flag`. The decoder checks the flag before each
  marker, while skipping stray or fill bytes, at each MCU row of a scan, between groups of eight
  rows during the final IDCT for unfinished progressive components, and per row when compacting
  single-component output. A set flag ends decoding with `Error::Io` of kind `Other`.
* `src/decoder/lossless.rs` checks the flag per scan, prediction and interleave row and between
  bands of 16,384 samples while converting output. The interleave runs by rows and the 8/16-bit
  conversion by bands, with the same output.
* `src/worker/mod.rs` and `src/worker/rayon.rs` pass the flag through to the output routines and
  check it per output row.

Without a flag, the decoder runs to completion or a decode error.

`Cargo.toml` also sets `[lints.rust] warnings = "allow"`: Cargo does not cap a path dependency's
lints, and this copy's own warnings are not Falcon's to fix (Falcon's lint table covers only its
workspace members). It changes no code. Keep it on a newer version.
