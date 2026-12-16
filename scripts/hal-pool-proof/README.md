# Vulkan command pool proof

This standalone harness opens the first discrete Vulkan adapter without a surface. It uses real HAL encoders, queue submissions, fences and `reset_all`. Verification needs a Vulkan 1.2 timeline-semaphore device, the Khronos validation layer and debug utils. It writes only generated RGBA data or CPU timing samples to the output path supplied. The output path is overwritten.

## Build both variants

From Falcon's `falcon/` directory, prepare two fresh scratch copies outside the checkout. This PowerShell example uses the project's lockfile to pin the shared dependencies. The proof crate is separate from the application workspace.

```powershell
$proofRoot = 'F:/FalconBuild/hal-proof-run'
$patchPath = (Resolve-Path vendor/wgpu-hal).Path.Replace('\','/')
foreach ($variant in 'base','patch') {
    $manifestDir = Join-Path $proofRoot $variant
    New-Item -ItemType Directory $manifestDir -ErrorAction Stop | Out-Null
    Copy-Item -Path ../scripts/hal-pool-proof/src -Destination $manifestDir -Recurse
    Copy-Item -Path ../scripts/hal-pool-proof/Cargo.toml,Cargo.lock -Destination $manifestDir
    if ($variant -eq 'patch') {
        Add-Content "$manifestDir/Cargo.toml" "`n[patch.crates-io]`nwgpu-hal = { path = '$patchPath' }"
    }
}
```

Run each release build from `falcon/` through the project's efficient-core launcher and PID/creation-time watchdog. Allow 15 minutes for a cold build. The first offline build resolves the proof's smaller lockfile from the seeded one. The two resulting lockfiles should differ only in the source/checksum of `wgpu-hal`.

```powershell
cargo build --release --offline --manifest-path "$proofRoot/base/Cargo.toml" --target-dir "$proofRoot/target-base"
cargo build --release --offline --manifest-path "$proofRoot/patch/Cargo.toml" --target-dir "$proofRoot/target-patch" --features census
```

## Compare pixels and retirement

Run each binary as a separate, bounded process. Set `VK_LOADER_DEBUG=layer` for verification. Where the validation layer is private, set `VK_LAYER_PATH` to its manifest directory in the child process. Check the loader's instance and device call stacks for `VK_LAYER_KHRONOS_validation` and the final zero error count. The layer-enabled instance has a second debug messenger which captures all validation warnings and errors during the device workload.

```powershell
& "$proofRoot/target-base/release/hal-pool-proof.exe" verify "$proofRoot/base.rgba"
& "$proofRoot/target-patch/release/hal-pool-proof.exe" verify "$proofRoot/patch.rgba"
fc.exe /b "$proofRoot/base.rgba" "$proofRoot/patch.rgba"
```

Each command buffer writes its own generated texel. The harness checks every readback against the CPU image before appending it to the output. A host-signalled timeline semaphore holds one 460-buffer submission at the queue scheduler while an independently completed encoder takes its 64th quiet reset. The submission fence must remain incomplete on both sides of that reset. The host releases the gate on request, with a 50 ms independent fallback and a five-second completion limit. The patched binary also asserts each live/free/reclaimed census and drop balance.

## Compare CPU reset time

Clear `VK_LOADER_DEBUG`, `VK_LAYER_PATH` and forced validation layers for timing. Both binaries use identical ordinary reset and burst cycles. Run in base, patch, patch, base order under the same priority and affinity, with separate CSV paths. Capture competing compiler activity and host load. For example, each command takes this form.

```powershell
& "$proofRoot/target-patch/release/hal-pool-proof.exe" time "$proofRoot/patch1.csv"
```

After 128 warm-up resets, `steady` rows measure 1,024 ordinary resets of 20 command buffers. Each of twelve `epoch` groups contains a 460-buffer burst at reset 0 followed by 256 ordinary resets. Reset 64 is the release slot. Compare its duration with the same slot in the pristine run. Average all 257 reset durations per group for the amortized cost. Durations in the CSV are host `Instant` nanoseconds around `reset_all` alone. Commands contain real texture transfers. Recording, allocations during recording, submission, fence waits and output are outside the interval. There are no GPU timestamp queries.
