# Falcon changes to wgpu-hal 29.0.3

Source: the published wgpu-hal 29.0.3 crate, licensed under MIT OR Apache-2.0.
The original licence files and source notices are retained. Registry package checksum:
`31f8e1a9e7a8512f276f7c62e018c7fa8d60954303fed2e5750114332049193f`.

Each entry says what the change is, why it is there, and what to put back on a newer wgpu-hal.
Every changed place in the source carries a comment that starts `Falcon patch`.
The patches cover `src/vulkan/` and `src/dx12/`. Metal, GLES and shared HAL source remain upstream bytes.
Falcon does not patch wgpu-core or wgpu, or change the device's memory-block hints here.

2026-11-18 (laptop graphics investigation, phase 1): preserve original Vulkan allocation refusals
before the existing error conversions fold host and device exhaustion into one out-of-memory error.
`src/vulkan/falcon_diag.rs` provides a single fixed, immutable first-refusal record, published with
an atomic state, and an atomic later-refusal count. A reader never waits for a writer. The recorder
allocates nothing, takes no lock, logs nothing and calls no driver code. Allocate, begin and end
command-buffer errors include a stable process-unique pool ID, its actual owned handle count,
the live-pool count at failure, and up to 96 UTF-8 bytes of the label HAL received. Labels are optional;
unlabelled raw buffers have no inferred purpose. End may report a failure from earlier recording.

The direct Vulkan-result error mappings in command, device, adapter, sampler, fence, queue and native
swapchain code observe the original result before retaining the upstream mapping and control flow.
Descriptor pool/descriptor-set and pipeline creation are observed before their intermediate errors
discard the original Vulkan result. The record includes host/device OOM, descriptor pool OOM and
descriptor fragmentation mapped to OOM. It does not fabricate a Vulkan result for HAL resource-limit
refusals or for gpu-allocator errors: that dependency already discarded the original result before
HAL receives it. No allocator dependency, panic-only call, or error-propagation policy is changed.

The same module supplies independently sampled process-wide Vulkan counters: command pools
created/destroyed/alive; raw command buffers allocated/freed/alive/on free lists; largest single-pool
handle count ever seen (a historical high-water, including destroyed pools); reclaimed handles and
successful pool-memory releases.
The pool's owned count includes handles removed from its free list even if begin/end fails; destroying
a pool counts Vulkan's implicit freeing of all its remaining buffers. These are handle counts, not
driver-private byte estimates, and concurrent counters are not a transactional snapshot.

To re-apply: carry the diagnostics module and its public Vulkan-only read API; add the Pool field,
successful-create/allocation/free-list-return/destruction hooks to CommandEncoder; retain the error
observers immediately before each direct Vulkan error conversion. Recheck the newer allocator and
all call sites first, particularly any changed ownership rules on failed begin/end and retirement.
Keep callbacks limited to reading the preallocated record and atomics. Never add driver calls or a
blocking lock to the read API. Falcon's app formats those values in `native/src/hal_diag.rs`.

2026-11-18 (command pool reclamation): each Vulkan encoder tracks the maximum number of returned
and discarded command buffers over its last 64 completed resets. It retains that demand plus
the greater of one batch (16) or 25% rounded up, rounded again to a whole batch. It allocates
only on demand. A short dip therefore keeps the recent peak available. After a burst of 460 with
20 per subsequent reset, the first eligible release frees 416 of 464, keeping 48. The cooldown
of 256 resets of the same encoder separates driver releases across repeated bursts. Unused cached
encoders accumulate no resets. The bound applies to successful recording and continued reuse.

In `src/vulkan/command.rs`, only `reset_all` can free surplus handles. Its caller provides a
closed encoder and every live command buffer, after pending GPU use has finished. It frees the
tail of the collected free list and requests `RELEASE_RESOURCES` on that reset alone. Diagnostics
count each freed handle immediately. They count a releasing reset only if the driver accepts it,
and record a reset refusal with the pool identity and no buffer label. Upstream reset error
propagation stays the same. The driver decides how many bytes it can give back.

To re-apply, recheck the newer HAL's encoder ownership, retirement contract and allocation batch.
Keep the `falcon_reclaim` history on the individual encoder. Advance it at the existing retirement
point, after both returned and discarded buffers have joined the list. Count explicit frees before
pool destruction and distinguish a successful releasing reset from an ordinary or failed one.

2026-11-18. The Windows headless renderer tests enable the dev-dependency feature
`falcon-test-buffer-refusal`. A thread-local label makes exactly one matching Vulkan buffer creation
return `DeviceError::OutOfMemory` before calling the driver. wgpu-core handles the real error and
constructs the invalid buffer as usual. The ordinary Falcon build has no injection code.

Falcon patch: `src/dx12/startup_trace.rs` exposes one calling-thread preparation scope through
`wgpu::hal`. The DX12 shader loader times specialization and Naga HLSL translation before the
stage-cache lookup, records cache hits, and times compilation only on a miss. The loaded compiler
container supplies FXC's DLL name, static DXC, or dynamic DXC's basename, including a custom DLL
basename. No external path enters the record. Successful stages and native pipeline states count
even if a later operation fails. The native stream, fallback graphics and compute PSO calls share
the same disjoint timing category. A scope performs no logging and measures no other thread;
without a scope these hooks take no clock. Falcon opens it only around the UI thread's first
Diagnostic glass preparation. Preparation order, shader bytes and driver calls stay the same.
To re-apply, retain the scope and the hooks before the stage-cache lookup, around the compiler,
and around all three native PSO routes; keep the compiler identity on the loaded container.

The optional packaging observer in `startup_trace` sees successful shader compiler calls from
every device and thread. It receives the label, generated source, entry point, target and time.
Only a packaging run installs it. Keep this hook at the compiler call after the memory cache.

The FXC branch of `load_shader` tries `shipped` after the device cache. The read-only package
file checks its own record boundaries, unique keys, bytecode markers and payload checksum.
Length-delimited keys cover the format version and the D3DCompile request, including the source
label and its nullness. The producer DLL version and both file digests describe the build.
Only the packaging tool reads the executable and compiler to obtain those digests.
Diagnostic logging times the shader file from open until its table is ready. A refused file or unmatched request takes the usual compiler
path. Both sources populate the device cache. The optional packaging sink records successful FXC
results across threads and devices. Keep flag calculation shared with the real compiler call.

2026-11-27 (ZOOMFIX, the Review jump list's zoom while a folder loads): textures are destroyed on a thread of the
device's own. Destroying a texture is a call into the graphics kernel (the free of its GPU address range, inside
`vkDestroyImage` on the owner's NVIDIA driver; the release of its resource and heap range on DX12), and the kernel makes
that call wait while it is busy, for example with a folder's uploads: 50 to 140 ms in the owner's runs. wgpu-core calls
`destroy_texture` on whichever thread lets go of a texture's last reference, which is very often the interface thread
in the middle of a frame (a layer, an image cache entry or a picture the window showed going, or a frame's submit
finding an earlier submission done). wgpu-core calls it only once the GPU no longer uses the texture, so it may go at
once, wherever.

- `src/vulkan/falcon_reap.rs` (new): each device starts a reaper thread. `Device::destroy_texture` hands an owned image
  and its memory to it, which destroys the image and frees the memory in upstream's order; the caller returns at once.
  A texture with a drop guard, or memory wgpu does not own, is destroyed in place as upstream does; with no reaper
  (its thread could not start) everything is destroyed in place. `Device::mem_allocator` is an `Arc<Mutex<..>>` so the
  reaper can free into it; the reaper is a `Device` field before `shared`, and its drop joins the thread, which lets go
  of the allocator before the device. Counters for Falcon's rows: `reaped()`, `destroyed_in_place_on_this_thread()`.
- `src/dx12/falcon_reap.rs` (new): the same for DX12. `suballocation::free_parts` is `free_resource`'s body apart
  from its context (`free_resource` calls it), so the reaper frees exactly as upstream frees in place.
- `src/vulkan/{mod,adapter,device}.rs`, `src/dx12/{mod,device,suballocation}.rs`: the fields, their construction and
  the two `destroy_texture`s; each changed place carries a `Falcon patch` comment.

Pinned by `native/platform-tests/layer_pool.rs` (`a_texture_a_frame_lets_go_is_not_destroyed_on_the_drawing_thread`:
on Vulkan and DX12, a zooming column's layer textures are destroyed by the reaper, none on the drawing thread). On a
newer wgpu-hal: put back the two modules, the shared allocator and the reaper field (Vulkan), the reaper field and
`free_parts` (DX12), and the two `destroy_texture` branches.

`Cargo.toml` also sets `[lints.rust] warnings = "allow"`: Cargo does not cap a path dependency's
lints, and this copy's own warnings are not Falcon's to fix (Falcon's lint table covers only its
workspace members). It changes no code. Keep it on a newer version.
