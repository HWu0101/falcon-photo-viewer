//! falcon-nvjpeg — optional GPU JPEG decode via NVIDIA nvJPEG (CUDA) using the
//! dedicated hardware JPEG unit with on-decode downscaling. A 45 MP Canon JPG
//! decodes in ~35 ms vs ~236 ms on the multithreaded CPU decoder; a 1/2 scale lands
//! the Reference path near the 4096 px target with no extra resize (PLAN §17).
//!
//! The CUDA DLLs are dlopen'd at runtime via `libloading`, so `falcon-app` BUILDS
//! and RUNS on machines without CUDA — [`NvjpegContext::new`] returns `None` there
//! and the caller falls back to the pure-Rust decoder. There is no link-time
//! dependency on the CUDA toolkit.
//!
//! Constraint: `nvjpegDecodeParamsSetScaleFactor` works only with the HARDWARE
//! backend, which decodes baseline single-scan JPEGs (Canon in-camera JPGs
//! qualify). Every decode is gated by `nvjpegDecoderJpegSupported`; an unsupported
//! bitstream or device failure can use the same input on the CPU. Only a shortage
//! of host memory stops the request for lack of space.

use std::os::raw::{c_int, c_uint, c_void};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use falcon_decode::{DecodeCaps, DecodeError, DecodedPixels, ImageDecoder, Shot};
use libloading::Library;

mod layout;
use layout::Layout;

fn nv(status: c_int) -> Result<(), DecodeError> {
    match status {
        0 => Ok(()),
        3 | 10 => Err(DecodeError::Corrupt), // bad or incomplete bitstream
        _ => Err(DecodeError::Device),
    }
}

fn cuda(status: c_int) -> Result<(), DecodeError> {
    match status {
        0 => Ok(()),
        _ => Err(DecodeError::Device),
    }
}

#[cfg(any(test, feature = "routing-test-probe"))]
thread_local! {
    static REFUSE: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) };
}

fn host_buffer(len: usize, _site: &'static str) -> Result<Vec<u8>, DecodeError> {
    #[cfg(any(test, feature = "routing-test-probe"))]
    let len = if REFUSE.get() == Some(_site) { REFUSE.take(); usize::MAX } else { len };
    // Like vec![0; len], request demand-zero pages so registration can commit them
    // directly. Vec::resize would first touch every page on the worker.
    let layout = std::alloc::Layout::array::<u8>(len).map_err(|_| DecodeError::Oom)?;
    if len == 0 { return Ok(Vec::new()); }
    // SAFETY: exact nonzero Vec<u8> layout, allocated and released by the global
    // allocator. alloc_zeroed initializes every byte. Null never enters Vec.
    unsafe {
        let p = std::alloc::alloc_zeroed(layout);
        if p.is_null() { return Err(DecodeError::Oom); }
        Ok(Vec::from_raw_parts(p, len, len))
    }
}

// nvjpegOutputFormat_t::NVJPEG_OUTPUT_RGBI — interleaved RGB in channel[0].
const NVJPEG_OUTPUT_RGBI: c_int = 5;
// nvjpegBackend_t::NVJPEG_BACKEND_HARDWARE — the dedicated NVJPG unit (does scaling).
const NVJPEG_BACKEND_HARDWARE: c_int = 3;
// cudaMemcpyKind::cudaMemcpyDeviceToHost.
const CUDA_MEMCPY_DEVICE_TO_HOST: c_int = 2;

// Opaque nvJPEG / CUDA handles. All are `*mut c_void`; the distinct aliases just
// document which handle each FFI slot expects.
type NvHandle = *mut c_void;
type NvDecoder = *mut c_void;
type NvState = *mut c_void;
type NvPinned = *mut c_void;
type NvDevice = *mut c_void;
type NvStream = *mut c_void;
type NvParams = *mut c_void;
type CudaStream = *mut c_void;

/// nvjpegImage_t — up to 4 channel planes + pitches. RGBI writes channel[0] only.
#[repr(C)]
struct NvjpegImage {
    channel: [*mut u8; 4],
    pitch: [usize; 4],
}

// Hand-declared FFI signatures (no bindgen — clang is absent). Status returns are
// `nvjpegStatus_t` / `cudaError_t`; 0 == success.
type FnCreateEx =
    unsafe extern "C" fn(c_int, *mut c_void, *mut c_void, c_uint, *mut NvHandle) -> c_int;
type FnDestroy = unsafe extern "C" fn(NvHandle) -> c_int;
type FnDecoderCreate = unsafe extern "C" fn(NvHandle, c_int, *mut NvDecoder) -> c_int;
type FnDecoderStateCreate = unsafe extern "C" fn(NvHandle, NvDecoder, *mut NvState) -> c_int;
type FnBufferPinnedCreate = unsafe extern "C" fn(NvHandle, *mut c_void, *mut NvPinned) -> c_int;
type FnBufferDeviceCreate = unsafe extern "C" fn(NvHandle, *mut c_void, *mut NvDevice) -> c_int;
type FnStateAttachPinned = unsafe extern "C" fn(NvState, NvPinned) -> c_int;
type FnStateAttachDevice = unsafe extern "C" fn(NvState, NvDevice) -> c_int;
type FnJpegStreamCreate = unsafe extern "C" fn(NvHandle, *mut NvStream) -> c_int;
type FnJpegStreamParse =
    unsafe extern "C" fn(NvHandle, *const u8, usize, c_int, c_int, NvStream) -> c_int;
type FnGetFrameDimensions = unsafe extern "C" fn(NvStream, *mut c_uint, *mut c_uint) -> c_int;
type FnDecodeParamsCreate = unsafe extern "C" fn(NvHandle, *mut NvParams) -> c_int;
type FnSetOutputFormat = unsafe extern "C" fn(NvParams, c_int) -> c_int;
type FnSetScaleFactor = unsafe extern "C" fn(NvParams, c_int) -> c_int;
type FnDecoderJpegSupported =
    unsafe extern "C" fn(NvDecoder, NvStream, NvParams, *mut c_int) -> c_int;
type FnDecodeJpeg = unsafe extern "C" fn(
    NvHandle,
    NvDecoder,
    NvState,
    NvStream,
    *mut NvjpegImage,
    NvParams,
    CudaStream,
) -> c_int;
// v0.8.152 (R3-L3): the six destroys that pair with the six creates above. Every one of them was
// missing from the table, which is why nothing could destroy the objects even in principle.
type FnDecoderDestroy = unsafe extern "C" fn(NvDecoder) -> c_int;
type FnJpegStateDestroy = unsafe extern "C" fn(NvState) -> c_int;
type FnBufferPinnedDestroy = unsafe extern "C" fn(NvPinned) -> c_int;
type FnBufferDeviceDestroy = unsafe extern "C" fn(NvDevice) -> c_int;
type FnJpegStreamDestroy = unsafe extern "C" fn(NvStream) -> c_int;
type FnDecodeParamsDestroy = unsafe extern "C" fn(NvParams) -> c_int;
type FnCudaMalloc = unsafe extern "C" fn(*mut *mut c_void, usize) -> c_int;
type FnCudaFree = unsafe extern "C" fn(*mut c_void) -> c_int;
type FnCudaMemcpy = unsafe extern "C" fn(*mut c_void, *const c_void, usize, c_int) -> c_int;
type FnCudaStreamSynchronize = unsafe extern "C" fn(CudaStream) -> c_int;
#[derive(Clone, Copy)]
struct HostPin {
    register: unsafe extern "C" fn(*mut c_void, usize, c_uint) -> c_int,
    unregister: unsafe extern "C" fn(*mut c_void) -> c_int,
}

/// Resolved entry points from `nvjpeg64_13.dll` + `cudart64_13.dll`. The two
/// `Library` handles are kept so the modules stay mapped for the table's lifetime.
#[expect(dead_code, reason = "`cudart` and `nvjpeg` are held, never read: dropping them would unmap the DLLs the entry points live in")]
struct Api {
    cudart: Library,
    nvjpeg: Library,
    create_ex: FnCreateEx,
    destroy: FnDestroy,
    decoder_create: FnDecoderCreate,
    decoder_state_create: FnDecoderStateCreate,
    buffer_pinned_create: FnBufferPinnedCreate,
    buffer_device_create: FnBufferDeviceCreate,
    state_attach_pinned: FnStateAttachPinned,
    state_attach_device: FnStateAttachDevice,
    jpeg_stream_create: FnJpegStreamCreate,
    jpeg_stream_parse: FnJpegStreamParse,
    header_supported: FnDecoderJpegSupported,
    parse_header: unsafe extern "C" fn(NvHandle, *const u8, usize, NvStream) -> c_int,
    cuda_mem_info: unsafe extern "C" fn(*mut usize, *mut usize) -> c_int,
    get_frame_dimensions: FnGetFrameDimensions,
    decode_params_create: FnDecodeParamsCreate,
    set_output_format: FnSetOutputFormat,
    set_scale_factor: FnSetScaleFactor,
    decoder_jpeg_supported: FnDecoderJpegSupported,
    decode_jpeg: FnDecodeJpeg,
    decoder_destroy: FnDecoderDestroy,
    jpeg_state_destroy: FnJpegStateDestroy,
    buffer_pinned_destroy: FnBufferPinnedDestroy,
    buffer_device_destroy: FnBufferDeviceDestroy,
    jpeg_stream_destroy: FnJpegStreamDestroy,
    decode_params_destroy: FnDecodeParamsDestroy,
    cuda_malloc: FnCudaMalloc,
    cuda_free: FnCudaFree,
    cuda_memcpy: FnCudaMemcpy,
    cuda_stream_synchronize: FnCudaStreamSynchronize,
    host_pin: Option<HostPin>,
}

/// Keep the toolkit first and preserve PATH order. A drive prefix alone
/// still depends on a current directory. UNC paths must never trigger a network lookup.
#[cfg(windows)]
fn library_candidates(
    name: &str,
    cuda: Option<&std::ffi::OsStr>,
    path: Option<&std::ffi::OsStr>,
) -> Vec<std::path::PathBuf> {
    use std::ffi::OsString;
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Component, PathBuf, Prefix};

    cuda.map(PathBuf::from)
        .into_iter()
        .map(|dir| dir.join(r"bin\x64"))
        .chain(path.into_iter().flat_map(std::env::split_paths))
        .filter_map(|dir| {
            // LoadLibraryEx requires backslashes. Preserve non-Unicode directory names.
            let wide: Vec<_> = dir.as_os_str().encode_wide()
                .map(|ch| if ch == b'/' as u16 { b'\\' as u16 } else { ch })
                .collect();
            let dir = PathBuf::from(OsString::from_wide(&wide));
            let Component::Prefix(prefix) = dir.components().next()? else { return None };
            (dir.is_absolute() && matches!(prefix.kind(), Prefix::Disk(_) | Prefix::VerbatimDisk(_)))
                .then(|| dir.join(name))
        })
        .collect()
}

#[cfg(windows)]
fn load_lib(name: &str) -> Option<Library> {
    use libloading::os::windows::{
        Library as WinLibrary, LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR, LOAD_LIBRARY_SEARCH_SYSTEM32,
    };
    let cuda = std::env::var_os("CUDA_PATH");
    let path = std::env::var_os("PATH");
    let flags = LOAD_LIBRARY_SEARCH_DLL_LOAD_DIR | LOAD_LIBRARY_SEARCH_SYSTEM32;
    library_candidates(name, cuda.as_deref(), path.as_deref())
        .into_iter()
        .filter(|file| file.is_file())
        // Trust the configured CUDA installation. Resolve its imports only beside
        // the selected DLL and in System32, even outside the Falcon process.
        .find_map(|file| unsafe { WinLibrary::load_with_flags(file, flags) }.ok().map(Library::from))
}

#[cfg(all(test, windows))]
mod candidate_tests {
    use super::library_candidates;
    use std::ffi::OsStr;

    #[test]
    fn toolkit_first_then_drive_paths_in_order() {
        let root = std::env::temp_dir();
        let cuda = root.join("cuda");
        let first = root.join("one");
        let second = root.join("two");
        let path = std::env::join_paths([&first, &second]).unwrap();
        let paths = library_candidates("a.dll", Some(OsStr::new(&cuda.to_string_lossy().replace('\\', "/"))), Some(&path));
        let expected = [cuda.join(r"bin\x64\a.dll"), first.join("a.dll"), second.join("a.dll")];
        assert_eq!(paths, expected);
        assert!(!paths[0].to_string_lossy().contains('/'));
    }

    #[test]
    fn ignores_relative_and_network_directories() {
        let path = OsStr::new(r";.;tools;\rooted;\\host\share;\\?\UNC\host\share;");
        assert!(library_candidates("a.dll", Some(OsStr::new("cuda")), Some(path)).is_empty());
    }
}

#[cfg(not(windows))]
/// Load a CUDA DLL: try the OS search path (CUDA `bin\x64` on PATH) first, then
/// the toolkit's `bin\x64` directly via `CUDA_PATH` so it works even when PATH was
/// never augmented. Returns `None` if absent (no CUDA → CPU fallback).
fn load_lib(name: &str) -> Option<Library> {
    unsafe {
        if let Ok(l) = Library::new(name) {
            return Some(l);
        }
        if let Ok(cuda) = std::env::var("CUDA_PATH") {
            if let Ok(l) = Library::new(format!("{cuda}\\bin\\x64\\{name}")) {
                return Some(l);
            }
        }
    }
    None
}

impl Api {
    /// dlopen both DLLs and resolve every symbol. `None` if a DLL or symbol is
    /// missing. Each `*lib.get(..).ok()?` ends its borrow at the statement's `;`,
    /// so the `Library` values are free to move into the struct afterwards.
    unsafe fn load() -> Option<Self> {
        // cudart first so it's resident when nvjpeg resolves its dependency on it.
        let cudart = load_lib("cudart64_13.dll")?;
        let nvjpeg = load_lib("nvjpeg64_13.dll")?;

        let create_ex: FnCreateEx = *nvjpeg.get(b"nvjpegCreateEx\0").ok()?;
        let destroy: FnDestroy = *nvjpeg.get(b"nvjpegDestroy\0").ok()?;
        let decoder_create: FnDecoderCreate = *nvjpeg.get(b"nvjpegDecoderCreate\0").ok()?;
        let decoder_state_create: FnDecoderStateCreate =
            *nvjpeg.get(b"nvjpegDecoderStateCreate\0").ok()?;
        let buffer_pinned_create: FnBufferPinnedCreate =
            *nvjpeg.get(b"nvjpegBufferPinnedCreate\0").ok()?;
        let buffer_device_create: FnBufferDeviceCreate =
            *nvjpeg.get(b"nvjpegBufferDeviceCreate\0").ok()?;
        let state_attach_pinned: FnStateAttachPinned =
            *nvjpeg.get(b"nvjpegStateAttachPinnedBuffer\0").ok()?;
        let state_attach_device: FnStateAttachDevice =
            *nvjpeg.get(b"nvjpegStateAttachDeviceBuffer\0").ok()?;
        let jpeg_stream_create: FnJpegStreamCreate = *nvjpeg.get(b"nvjpegJpegStreamCreate\0").ok()?;
        let jpeg_stream_parse: FnJpegStreamParse = *nvjpeg.get(b"nvjpegJpegStreamParse\0").ok()?;
        let get_frame_dimensions: FnGetFrameDimensions =
            *nvjpeg.get(b"nvjpegJpegStreamGetFrameDimensions\0").ok()?;
        let decode_params_create: FnDecodeParamsCreate =
            *nvjpeg.get(b"nvjpegDecodeParamsCreate\0").ok()?;
        let set_output_format: FnSetOutputFormat =
            *nvjpeg.get(b"nvjpegDecodeParamsSetOutputFormat\0").ok()?;
        let set_scale_factor: FnSetScaleFactor =
            *nvjpeg.get(b"nvjpegDecodeParamsSetScaleFactor\0").ok()?;
        let decoder_jpeg_supported: FnDecoderJpegSupported =
            *nvjpeg.get(b"nvjpegDecoderJpegSupported\0").ok()?;
        let decode_jpeg: FnDecodeJpeg = *nvjpeg.get(b"nvjpegDecodeJpeg\0").ok()?;
        // v0.8.152 (R3-L3). Resolved with `.ok()?` like every other symbol: each of these ships in
        // the same nvJPEG API generation as the `…Create` above it, so a DLL that has the creates
        // and not the destroys is not a configuration that exists — and if it somehow did, the
        // honest answer is the CPU fallback rather than a context that cannot clean up after itself.
        let decoder_destroy: FnDecoderDestroy = *nvjpeg.get(b"nvjpegDecoderDestroy\0").ok()?;
        let jpeg_state_destroy: FnJpegStateDestroy = *nvjpeg.get(b"nvjpegJpegStateDestroy\0").ok()?;
        let buffer_pinned_destroy: FnBufferPinnedDestroy =
            *nvjpeg.get(b"nvjpegBufferPinnedDestroy\0").ok()?;
        let buffer_device_destroy: FnBufferDeviceDestroy =
            *nvjpeg.get(b"nvjpegBufferDeviceDestroy\0").ok()?;
        let jpeg_stream_destroy: FnJpegStreamDestroy =
            *nvjpeg.get(b"nvjpegJpegStreamDestroy\0").ok()?;
        let decode_params_destroy: FnDecodeParamsDestroy =
            *nvjpeg.get(b"nvjpegDecodeParamsDestroy\0").ok()?;

        let cuda_malloc: FnCudaMalloc = *cudart.get(b"cudaMalloc\0").ok()?;
        let cuda_free: FnCudaFree = *cudart.get(b"cudaFree\0").ok()?;
        let cuda_memcpy: FnCudaMemcpy = *cudart.get(b"cudaMemcpy\0").ok()?;
        let cuda_stream_synchronize: FnCudaStreamSynchronize =
            *cudart.get(b"cudaStreamSynchronize\0").ok()?;

        let host_pin = cudart.get(b"cudaHostRegister\0").ok()
            .zip(cudart.get(b"cudaHostUnregister\0").ok())
            .map(|(register, unregister)| HostPin { register: *register, unregister: *unregister });
        Some(Api {
            host_pin,
            header_supported: *nvjpeg.get(b"nvjpegDecodeBatchedSupportedEx\0").ok()?,
            parse_header: *nvjpeg.get(b"nvjpegJpegStreamParseHeader\0").ok()?,
            cuda_mem_info: *cudart.get(b"cudaMemGetInfo\0").ok()?,
            cudart,
            nvjpeg,
            create_ex,
            destroy,
            decoder_create,
            decoder_state_create,
            buffer_pinned_create,
            buffer_device_create,
            state_attach_pinned,
            state_attach_device,
            jpeg_stream_create,
            jpeg_stream_parse,
            get_frame_dimensions,
            decode_params_create,
            set_output_format,
            set_scale_factor,
            decoder_jpeg_supported,
            decode_jpeg,
            decoder_destroy,
            jpeg_state_destroy,
            buffer_pinned_destroy,
            buffer_device_destroy,
            jpeg_stream_destroy,
            decode_params_destroy,
            cuda_malloc,
            cuda_free,
            cuda_memcpy,
            cuda_stream_synchronize,
        })
    }
}

/// A persistent hardware-backend nvJPEG decode context: handle, decoder, state,
/// attached pinned/device staging buffers, a reusable jpeg-stream parser, decode
/// params (output = RGBI), and one growable device output buffer reused across
/// decodes. Build once with [`new`](Self::new); call [`decode_scaled`] per image.
pub struct NvjpegContext {
    api: Api,
    handle: NvHandle,
    decoder: NvDecoder,
    state: NvState,
    /// v0.8.152 (R3-L3): the two staging buffers are now HELD. They used to be dropped on the floor
    /// the instant `state_attach_*` returned, so they could not have been destroyed even by a `Drop`
    /// that wanted to — the handles were simply gone.
    pinned: NvPinned,
    device: NvDevice,
    stream: NvStream,
    params: NvParams,
    /// Persistent device output buffer, grown on demand (avoids malloc/free per call).
    dev_buf: *mut c_void,
    dev_cap: usize,
    #[cfg(feature = "routing-test-probe")]
    pub refuse_next: Option<&'static str>,
}

/// v0.8.152 (R3-L3) — **the teardown, written ONCE and called from both places that owe it.**
///
/// `new()` creates six nvJPEG objects. Before this, `fail()` destroyed only the top-level handle and
/// `Drop` destroyed only `dev_buf` + the handle, so every setup failure leaked a decoder, a state
/// and two staging buffers, and the steady-state process leaked one of each. Bounded, honestly — the
/// app holds one context for the process's lifetime, so the leak did not GROW — but it made a
/// repeated failed `new()` cost real device memory and it foreclosed any future per-thread or
/// per-folder context.
///
/// **DESTROY ORDER: exactly the reverse of creation** — params, stream, device buffer, pinned
/// buffer, state, decoder — with the top-level handle destroyed by the caller afterwards, because
/// every one of these was created FROM that handle. The buffers go before the state they are
/// attached to, matching NVIDIA's own decoupled-decode sample; the state is destroyed immediately
/// after and never touched in between.
///
/// Each argument may be null (that is how a partially-built context is torn down) and a null is
/// skipped rather than passed to a destroy that would reject it.
///
/// # Safety
/// Every non-null handle must be a live object created from `api`'s nvJPEG handle, and none may be
/// used afterwards.
unsafe fn destroy_children(
    api: &Api,
    decoder: NvDecoder,
    state: NvState,
    pinned: NvPinned,
    device: NvDevice,
    stream: NvStream,
    params: NvParams,
) {
    if !params.is_null() {
        (api.decode_params_destroy)(params);
    }
    if !stream.is_null() {
        (api.jpeg_stream_destroy)(stream);
    }
    if !device.is_null() {
        (api.buffer_device_destroy)(device);
    }
    if !pinned.is_null() {
        (api.buffer_pinned_destroy)(pinned);
    }
    if !state.is_null() {
        (api.jpeg_state_destroy)(state);
    }
    if !decoder.is_null() {
        (api.decoder_destroy)(decoder);
    }
}

// The raw handles/pointers are only ever touched while the owner holds the context
// (the app wraps it in a `Mutex`), so it's safe to move between threads. Not `Sync`
// — concurrent decodes must serialize through the mutex.
unsafe impl Send for NvjpegContext {}

impl NvjpegContext {
    /// Initialise the hardware-backend decode context. Returns `None` when CUDA /
    /// nvJPEG is unavailable or the hardware backend can't be created (e.g. no
    /// NVJPG unit), so the caller can fall back to the CPU decoder.
    pub fn new() -> Option<Self> {
        unsafe {
            let api = Api::load()?;

            let mut handle: NvHandle = ptr::null_mut();
            if (api.create_ex)(
                NVJPEG_BACKEND_HARDWARE,
                ptr::null_mut(),
                ptr::null_mut(),
                0,
                &mut handle,
            ) != 0
            {
                return None;
            }
            // Every child starts null and is filled in as it is created, so the one failure path
            // below can tear down whatever exists at the moment it is taken (v0.8.152, R3-L3 — it
            // used to destroy the handle alone and leak the rest, on EVERY setup failure).
            let mut decoder: NvDecoder = ptr::null_mut();
            let mut state: NvState = ptr::null_mut();
            let mut pinned: NvPinned = ptr::null_mut();
            let mut device: NvDevice = ptr::null_mut();
            let mut stream: NvStream = ptr::null_mut();
            let mut params: NvParams = ptr::null_mut();

            macro_rules! fail {
                () => {{
                    destroy_children(&api, decoder, state, pinned, device, stream, params);
                    (api.destroy)(handle);
                    return None;
                }};
            }

            if (api.decoder_create)(handle, NVJPEG_BACKEND_HARDWARE, &mut decoder) != 0 {
                fail!();
            }
            if (api.decoder_state_create)(handle, decoder, &mut state) != 0 {
                fail!();
            }
            if (api.buffer_pinned_create)(handle, ptr::null_mut(), &mut pinned) != 0 {
                fail!();
            }
            if (api.buffer_device_create)(handle, ptr::null_mut(), &mut device) != 0 {
                fail!();
            }
            if (api.state_attach_pinned)(state, pinned) != 0
                || (api.state_attach_device)(state, device) != 0
            {
                fail!();
            }
            if (api.jpeg_stream_create)(handle, &mut stream) != 0 {
                fail!();
            }
            if (api.decode_params_create)(handle, &mut params) != 0 {
                fail!();
            }
            if (api.set_output_format)(params, NVJPEG_OUTPUT_RGBI) != 0 {
                fail!();
            }

            Some(NvjpegContext {
                api,
                handle,
                decoder,
                state,
                pinned,
                device,
                stream,
                params,
                dev_buf: ptr::null_mut(),
                dev_cap: 0,
                #[cfg(feature = "routing-test-probe")]
                refuse_next: None,
            })
        }
    }

    /// Compatibility entry points used by the standalone probes. Workers retain the typed result.
    pub fn decode_scaled(&mut self, jpeg: &[u8], long_side: u32) -> Option<(Vec<u8>, u32, u32)> {
        self.decode(jpeg, long_side, false).ok()?.into_rgb8()
    }

    pub fn decode_full_yuv(&mut self, jpeg: &[u8], max_long: u32) -> Option<YuvFrame> {
        match self.decode(jpeg, max_long, true).ok()? {
            DecodedPixels::PlanarYuv { y, cb, cr, w, h, cw, ch } => Some(YuvFrame { y, cb, cr, w, h, cw, ch }),
            _ => None,
        }
    }

    fn inspect(&mut self, bytes: &[u8], target: u32, planar: bool, header: bool) -> Result<Layout, DecodeError> {
        const NVJPEG_OUTPUT_YUV: c_int = 1;
        unsafe {
            // Always set both parameters. The same decoder serves YUV, scaled and native RGB.
            let format = if planar { NVJPEG_OUTPUT_YUV } else { NVJPEG_OUTPUT_RGBI };
            nv((self.api.set_output_format)(self.params, format))?;
            if header {
                nv((self.api.parse_header)(self.handle, bytes.as_ptr(), bytes.len(), self.stream))?;
            } else {
                nv((self.api.jpeg_stream_parse)(self.handle, bytes.as_ptr(), bytes.len(), 0, 0, self.stream))?;
            }
            let (mut w, mut h) = (0, 0);
            nv((self.api.get_frame_dimensions)(self.stream, &mut w, &mut h))?;
            // Chroma subsampling reported by the driver varied between consecutive parses.
            // Size planes from the actual SOF, with 1x1 Cb and Cr sampling.
            let sampling = if planar { Some(sof_y_sampling(bytes).ok_or(DecodeError::Unsupported)?) } else { None };
            let layout = Layout::new(w, h, target, sampling)?;
            nv((self.api.set_scale_factor)(self.params, layout.scale))?;
            let mut unsupported = -1;
            if header {
                // Only the hardware handle's batched query accepts a header-only stream.
                nv((self.api.header_supported)(self.handle, self.stream, self.params, &mut unsupported))?;
            } else {
                nv((self.api.decoder_jpeg_supported)(self.decoder, self.stream, self.params, &mut unsupported))?;
            }
            // This output is a boolean refusal, not the API status.
            if unsupported != 0 { return Err(DecodeError::Unsupported); }
            Ok(layout)
        }
    }

    fn room(&self, plan: &Layout, remaining: usize) -> Result<(), DecodeError> {
        let (mut free, mut total) = (0, 0);
        unsafe { cuda((self.api.cuda_mem_info)(&mut free, &mut total))?; }
        #[cfg(any(test, feature = "routing-test-probe"))]
        match REFUSE.get() {
            Some("host-room") => { REFUSE.take(); return plan.check_room(remaining, Some(0), free, self.dev_cap); }
            Some("device-room") => { REFUSE.take(); return plan.check_room(remaining, None, 0, 0); }
            _ => {}
        }
        plan.check_room(remaining, falcon_decode::avail_ram_bytes(), free, self.dev_cap)
    }

    fn decode(&mut self, jpeg: &[u8], target: u32, planar: bool) -> Result<DecodedPixels, DecodeError> {
        let plan = self.inspect(jpeg, target, planar, false)?;
        self.room(&plan, 0)?;
        self.submit(plan)
    }

    fn submit(&mut self, plan: Layout) -> Result<DecodedPixels, DecodeError> {
        let Layout { w, h, cw, ch, first, chroma, device, .. } = plan;
        unsafe {
            self.ensure_dev(device)?;
            let base = self.dev_buf.cast::<u8>();
            let mut img = if chroma == 0 {
                NvjpegImage {
                    channel: [base, ptr::null_mut(), ptr::null_mut(), ptr::null_mut()],
                    pitch: [w as usize * 3, 0, 0, 0],
                }
            } else {
                NvjpegImage {
                    channel: [base, base.add(first), base.add(first + chroma), ptr::null_mut()],
                    pitch: [w as usize, cw as usize, cw as usize, 0],
                }
            };
            let submitted = nv((self.api.decode_jpeg)(
                self.handle, self.decoder, self.state, self.stream, &mut img, self.params, ptr::null_mut(),
            ));
            #[cfg(any(test, feature = "routing-test-probe"))]
            let submitted = if REFUSE.get() == Some("execution") {
                REFUSE.take();
                nv(6)
            } else { submitted };
            let sync = || cuda((self.api.cuda_stream_synchronize)(ptr::null_mut()));
            let copy = |dst: &mut [u8], off: usize| cuda((self.api.cuda_memcpy)(
                dst.as_mut_ptr().cast(), base.add(off).cast(), dst.len(), CUDA_MEMCPY_DEVICE_TO_HOST,
            ));
            // Even an early driver error may have queued work borrowing the input.
            if let Err(e) = submitted {
                sync()?;
                return Err(e);
            }
            if chroma == 0 {
                sync()?;
                let mut data = host_buffer(first, "rgb")?;
                copy(&mut data, 0)?;
                return Ok(DecodedPixels::Rgb8 { data, w, h });
            }
            let [y, cb, cr] = receive_yuv_planes(
                self.api.host_pin,
                || Ok([host_buffer(first, "y")?, host_buffer(chroma, "cb")?, host_buffer(chroma, "cr")?]),
                sync, copy,
            )?;
            Ok(DecodedPixels::PlanarYuv { y, cb, cr, w, h, cw, ch })
        }
    }

    /// BENCH-ONLY wrapper (`bench-yuv`, spikes-decode-bench): total plane bytes + dims.
    #[cfg(feature = "bench-yuv")]
    pub fn decode_full_yuv_bench(&mut self, jpeg: &[u8]) -> Option<(usize, u32, u32)> {
        self.decode_full_yuv(jpeg, 0)
            .map(|f| (f.y.len() + f.cb.len() + f.cr.len(), f.w, f.h))
    }

    /// Ensure the device output buffer holds at least `need` bytes (grow-only).
    unsafe fn ensure_dev(&mut self, need: usize) -> Result<(), DecodeError> {
        #[cfg(any(test, feature = "routing-test-probe"))]
        if REFUSE.get() == Some("device") { REFUSE.take(); return cuda(2); }
        if need <= self.dev_cap && !self.dev_buf.is_null() { return Ok(()); }
        if !self.dev_buf.is_null() {
            let old = std::mem::replace(&mut self.dev_buf, ptr::null_mut());
            self.dev_cap = 0;
            cuda((self.api.cuda_free)(old))?;
        }
        let mut p = ptr::null_mut();
        cuda((self.api.cuda_malloc)(&mut p, need))?;
        if p.is_null() { return Err(DecodeError::Device); }
        self.dev_buf = p;
        self.dev_cap = need;
        Ok(())
    }
}

impl Drop for NvjpegContext {
    fn drop(&mut self) {
        unsafe {
            if !self.dev_buf.is_null() {
                (self.api.cuda_free)(self.dev_buf);
            }
            // v0.8.152 (R3-L3): the six children, in `destroy_children`'s documented reverse-of-
            // creation order — then the handle they were all created from, last.
            destroy_children(
                &self.api,
                self.decoder,
                self.state,
                self.pinned,
                self.device,
                self.stream,
                self.params,
            );
            if !self.handle.is_null() {
                (self.api.destroy)(self.handle);
            }
        }
    }
}

/// Full-res planar-YUV decode result (U2): tight Y/Cb/Cr planes as stored in the bitstream.
/// `w`/`h` = luma dims; `cw`/`ch` = chroma dims (per the SOF's subsampling divisors).
pub struct YuvFrame {
    pub y: Vec<u8>,
    pub cb: Vec<u8>,
    pub cr: Vec<u8>,
    pub w: u32,
    pub h: u32,
    pub cw: u32,
    pub ch: u32,
}

// Never return registered heap storage to Rust's allocator. If a failed driver cannot
// release a registration even on retry, keep only those in-flight pages alive until
// process exit and stop registering new ones. A refused registration uses pageable memory.
static PINNING_FAILED: AtomicBool = AtomicBool::new(false);

struct HostPlane {
    bytes: Vec<u8>,
    registration: Option<HostPin>,
}

impl HostPlane {
    fn prepare(&mut self, pin: Option<HostPin>) -> bool {
        // Avoid registration overhead on small planes. Registration commits the pages too.
        if let Some(pin) = pin.filter(|_| self.bytes.len() >= 1 << 20) {
            let status = unsafe { (pin.register)(self.bytes.as_mut_ptr().cast(), self.bytes.len(), 0) };
            match status {
                0 => {
                    self.registration = Some(pin);
                    return true;
                }
                // Invalid/overlapping range, allocation refused, already registered, or
                // registration not permitted/supported. The pageable copy still works.
                1 | 2 | 712 | 800 | 801 => {}
                _ => return false, // may be an asynchronous device fault: the processor decodes
            }
        }
        // A zeroed allocation can still be backed by demand-zero pages. Touch each one
        // while the GPU decodes, including the last page of an unaligned allocation.
        for byte in self.bytes.iter_mut().step_by(4096) {
            unsafe { ptr::write_volatile(byte, 0) };
        }
        if let Some(last) = self.bytes.last_mut() {
            unsafe { ptr::write_volatile(last, 0) };
        }
        true
    }

    fn release(&mut self) -> Result<(), DecodeError> {
        let Some(pin) = self.registration.take() else { return Ok(()) };
        let release = || unsafe { (pin.unregister)(self.bytes.as_ptr() as *mut c_void) };
        // A runtime call can report an earlier asynchronous error. Retry before giving up;
        // cudaErrorHostMemoryNotRegistered also confirms there is no registration left.
        let status = release();
        if status == 0 { return Ok(()); }
        if status != 713 && !matches!(release(), 0 | 713) {
            PINNING_FAILED.store(true, Ordering::Release);
            std::mem::forget(std::mem::take(&mut self.bytes));
        }
        // Cleanup may have succeeded on retry, but a late driver fault invalidates this frame.
        cuda(status)
    }
}

impl Drop for HostPlane {
    fn drop(&mut self) { let _ = self.release(); }
}

/// Finish an already submitted planar decode and copy its tightly packed device output.
fn receive_yuv_planes(
    pin: Option<HostPin>,
    prepare: impl FnOnce() -> Result<[Vec<u8>; 3], DecodeError>,
    synchronize: impl FnOnce() -> Result<(), DecodeError>,
    mut copy: impl FnMut(&mut [u8], usize) -> Result<(), DecodeError>,
) -> Result<[Vec<u8>; 3], DecodeError> {
    // Preparation overlaps GPU work. Always drain the stream before returning,
    // including when allocation of the second or third plane fails.
    let mut planes = prepare().map(|buffers| buffers.map(|bytes| HostPlane { bytes, registration: None }));
    let pin = pin.filter(|_| !PINNING_FAILED.load(Ordering::Acquire));
    let prepared = planes.as_mut().is_ok_and(|p| p.iter_mut().all(|plane| plane.prepare(pin)));
    let done = synchronize();
    let mut planes = planes?;
    done?;
    if !prepared { return Err(DecodeError::Device); }
    let mut offset = 0;
    for plane in &mut planes {
        copy(&mut plane.bytes, offset)?;
        offset += plane.bytes.len();
    }
    for plane in &mut planes { plane.release()?; }
    Ok(planes.map(|mut plane| std::mem::take(&mut plane.bytes)))
}

/// v0.9.1 (P5, PLAN §65): the nvJPEG implementor of `falcon_decode::ImageDecoder`. Bridges the CUDA
/// hardware JPEG unit into the portable decode seam so the render workers call one trait for both the
/// GPU and CPU paths (and a future macOS `ImageIODecoder` slots in the same way). Per-worker
/// (`&mut self`), like the wrapped [`NvjpegContext`]; the app builds one for the detail worker and one
/// for the ROI worker.
///
/// Layout choice mirrors the three trait shapes:
///   * [`decode_scaled`](ImageDecoder::decode_scaled) — planar YUV first (when the runtime
///     `yuv_enabled` latch is set AND the source fits `target_long`), else the on-device-scaled RGBI
///     path. This serves the detail tier (`target_long = ddim`), whose YUV-miss→RGBI fallthrough is
///     the intended unified path (the Rgb8 is used).
///   * [`decode_yuv`](ImageDecoder::decode_yuv) — native planar YUV **or nothing** (`Err(Unsupported)`,
///     NO RGBI fallthrough): the ROI **YUV tile** route. A YUV miss bails to the RGB source route
///     WITHOUT a wasted full-res RGBI decode (v0.9.2 fix — decode_scaled's fallthrough would have
///     decoded RGBI here only for the ROI call site to discard it).
///   * [`decode_full`](ImageDecoder::decode_full) — native RGBI **only** (never YUV): the ROI RGB
///     source buffer that `crop_region_norm` Lanczos-downscales per tile.
///
/// Only an unsupported layout tries another layout. Device failures go straight
/// to the processor. A host memory refusal is terminal for this request.
pub struct NvJpegDecoder {
    ctx: NvjpegContext,
    /// The app's runtime YUV latch (shared `Arc`); flips off if the fused GPU upload pipeline ever
    /// fails to build, at which point this decoder stops emitting planar YUV.
    yuv_enabled: Arc<AtomicBool>,
}

pub enum Request {
    Detail { target: u32, yuv: bool },
    Planes,
    Rgb,
}

impl NvJpegDecoder {
    /// Wrap an already-initialised context (the app creates the context before wgpu, then hands it
    /// here) with the shared `yuv_enabled` latch.
    pub fn new(ctx: NvjpegContext, yuv_enabled: Arc<AtomicBool>) -> Self {
        #[cfg(feature = "routing-test-probe")]
        REFUSE.set(ctx.refuse_next);
        Self { ctx, yuv_enabled }
    }

    /// Convenience: create a fresh context AND wrap it; `None` when CUDA/nvJPEG is unavailable.
    pub fn create(yuv_enabled: Arc<AtomicBool>) -> Option<Self> {
        NvjpegContext::new().map(|ctx| Self::new(ctx, yuv_enabled))
    }

    /// Leave the same verified source with the worker on a recoverable miss.
    /// A bad stream needs the CPU reader's normal truncation/corruption decision.
    pub fn request<'a>(
        &mut self, input: &mut Option<falcon_decode::CardJpeg<'a>>, shot: &'a Shot, storage: Vec<u8>,
        mode: Request, cancelled: impl Fn() -> bool, after_read: impl FnOnce(),
    ) -> Result<Option<DecodedPixels>, DecodeError> {
        if cancelled() { return Err(DecodeError::Cancelled); }
        if input.is_none() {
            match falcon_decode::CardJpeg::open(shot, storage) {
                Ok(source) => *input = Some(source),
                Err(DecodeError::Unsupported) => return Ok(None),
                Err(e) => return Err(e),
            }
        }
        let source = input.as_mut().ok_or(DecodeError::Unsupported)?;
        let result = match mode {
            Request::Detail { target, yuv } => self.detail(source, target, yuv, &cancelled),
            Request::Planes => self.attempt(source, 0, true, &cancelled, after_read),
            Request::Rgb => self.attempt(source, 0, false, &cancelled, after_read),
        };
        match result {
            Ok(pixels) => Ok(Some(pixels)),
            Err(reason @ (DecodeError::Unsupported | DecodeError::Device)) => {
                if cancelled() { return Err(DecodeError::Cancelled); }
                source.verify()?;
                if reason == DecodeError::Device { return Err(reason); }
                Ok(None)
            }
            Err(e) => Err(e),
        }
    }

    /// Try exactly one layout. The caller owns this input across YUV, RGB and
    /// CPU fallback, and drops it as soon as the last decoder returns.
    fn attempt(
        &mut self, source: &mut falcon_decode::CardJpeg<'_>, target: u32, planar: bool,
        cancelled: impl Fn() -> bool, after_read: impl FnOnce(),
    ) -> Result<DecodedPixels, DecodeError> {
        if cancelled() { return Err(DecodeError::Cancelled); }
        if planar && !self.yuv_enabled.load(Ordering::Relaxed) { return Err(DecodeError::Unsupported); }
        layout::header(source, &cancelled)?;
        let remaining = source.remaining();
        let plan = self.ctx.inspect(source.buffered(), target, planar, remaining != 0)?;
        // Native zoom keeps only the RGB source here. Detail also needs
        // room to finish its RGB output after releasing large input storage.
        let finish = if !planar && target > 0 {
            falcon_decode::crop_work_bytes(plan.w, plan.h, (0., 0., 1., 1.), target)
                .ok_or(DecodeError::Oom)?
        } else { 0 };
        self.ctx.room(&plan, source.additional().max(finish))?;
        if cancelled() { return Err(DecodeError::Cancelled); }
        let bytes = source.complete(&cancelled)?;
        after_read();
        if cancelled() { return Err(DecodeError::Cancelled); }
        #[cfg(test)]
        if REFUSE.get() == Some("unsupported") {
            REFUSE.take();
            return Err(DecodeError::Unsupported);
        }
        let plan = if remaining != 0 {
            // The full stream remains authoritative for support and FFI dimensions.
            self.ctx.inspect(bytes, target, planar, false)?
        } else { plan };
        let result = self.ctx.submit(plan);
        source.verify()?;
        if cancelled() { return Err(DecodeError::Cancelled); }
        result
    }

    fn detail(
        &mut self, source: &mut falcon_decode::CardJpeg<'_>, target: u32,
        yuv: bool, cancelled: impl Fn() -> bool,
    ) -> Result<DecodedPixels, DecodeError> {
        if yuv {
            match self.attempt(source, target, true, &cancelled, || {}) {
                Err(DecodeError::Unsupported) => {}
                other => return other,
            }
        }
        self.attempt(source, target, false, cancelled, || {})
    }

    pub fn decode_scaled_reusing(
        &mut self, shot: &Shot, target: u32, input: &mut Vec<u8>,
    ) -> Result<DecodedPixels, DecodeError> {
        let mut source = falcon_decode::CardJpeg::open(shot, std::mem::take(input))?;
        let result = self.detail(&mut source, target, true, || false);
        *input = reusable_input_storage(source.into_storage());
        result
    }

    pub fn decode_scaled_rgbi(&mut self, shot: &Shot, target: u32) -> Result<DecodedPixels, DecodeError> {
        let mut source = falcon_decode::CardJpeg::open(shot, Vec::new())?;
        self.attempt(&mut source, target, false, || false, || {})
    }

    pub fn decode_full_observed(&mut self, shot: &Shot, after_read: impl FnOnce()) -> Result<DecodedPixels, DecodeError> {
        let mut source = falcon_decode::CardJpeg::open(shot, Vec::new())?;
        self.attempt(&mut source, 0, false, || false, after_read)
    }

    pub fn decode_yuv_observed(&mut self, shot: &Shot, after_read: impl FnOnce()) -> Result<DecodedPixels, DecodeError> {
        let mut source = falcon_decode::CardJpeg::open(shot, Vec::new())?;
        self.attempt(&mut source, 0, true, || false, after_read)
    }
}

pub fn reusable_input_storage(mut bytes: Vec<u8>) -> Vec<u8> {
    // A short file in a burst still needs the larger buffer for its next neighbour.
    // Larger inputs decode at their normal size but only occupy RAM for their own job.
    const MAX_SPARE_BYTES: usize = 32 << 20;
    if bytes.capacity() <= MAX_SPARE_BYTES {
        bytes.clear();
        bytes
    } else {
        Vec::new()
    }
}

impl ImageDecoder for NvJpegDecoder {
    fn caps(&self) -> DecodeCaps {
        DecodeCaps { yields_yuv: true }
    }

    fn probe_dims(&mut self, shot: &Shot) -> Option<(u32, u32)> {
        // The shared probe also handles non-JPEG pictures and name mismatches.
        falcon_decode::source_dimensions(shot)
    }

    fn decode_scaled(&mut self, shot: &Shot, target_long: u32) -> Result<DecodedPixels, DecodeError> {
        self.decode_scaled_reusing(shot, target_long, &mut Vec::new())
    }

    fn decode_full(&mut self, shot: &Shot) -> Result<DecodedPixels, DecodeError> {
        self.decode_full_observed(shot, || {})
    }

    fn decode_yuv(&mut self, shot: &Shot) -> Result<DecodedPixels, DecodeError> {
        self.decode_yuv_observed(shot, || {})
    }
}

/// Read the SOF0/1/2 Y-component sampling factors (h, v) from the raw JPEG —
/// the chroma-plane divisors for standard files whose chroma components are 1×1
/// (422 → (2,1), 420 → (2,2), 444 → (1,1)). None for gray / nonstandard chroma.
pub fn sof_y_sampling(jpeg: &[u8]) -> Option<(usize, usize)> {
    layout::sampling(jpeg)
}

/// Choose an nvJPEG scale factor (0=1/1, 1=1/2, 2=1/4, 3=1/8) so the scaled long
/// side is closest to `target`. `full_long <= target` ⇒ no downscale (never upscale).
fn scale_factor(full_long: u32, target: u32) -> c_int {
    if target == 0 || full_long <= target {
        return 0;
    }
    let ratio = full_long as f32 / target as f32;
    (ratio.log2().round() as i32).clamp(0, 3)
}

#[cfg(test)]
mod tests {
    use super::{scale_factor, sof_y_sampling, DecodeError};
    fn transfer(ok: bool) -> Result<(), DecodeError> {
        ok.then_some(()).ok_or(DecodeError::Device)
    }

    #[test]
    fn a_shorter_input_keeps_the_browse_buffer_but_an_oversized_input_releases_it() {
        let mut bytes = Vec::with_capacity(8192);
        bytes.resize(1024, 0);
        let address = bytes.as_ptr();
        let empty = super::reusable_input_storage(bytes);
        assert!(empty.is_empty());
        assert_eq!(empty.as_ptr(), address, "a shorter JPEG must not restart the allocation cycle");
        assert_eq!(super::reusable_input_storage(vec![0; (32 << 20) + 1]).capacity(), 0);
    }

    #[test]
    fn prepare_yuv_destinations_during_decode_and_copy_only_a_completed_picture() {
        use std::cell::Cell;
        let waiting = Cell::new(true);
        let source: Vec<u8> = (0..10_003).map(|i| (i % 251) as u8).collect();
        for success in [false, true] {
            waiting.set(true);
            let planes = super::receive_yuv_planes(
                None,
                || {
                    assert!(waiting.get(), "host preparation must overlap the pending decode");
                    Ok([vec![255; 9_001], vec![255; 501], vec![255; 501]])
                },
                || { waiting.set(false); transfer(success) },
                |plane, offset| {
                    assert!(success && !waiting.get(), "never copy unfinished device output");
                    assert!(plane.iter().step_by(4096).all(|&b| b == 0));
                    assert_eq!(plane.last(), Some(&0));
                    plane.copy_from_slice(&source[offset..offset + plane.len()]);
                    Ok(())
                },
            );
            if success {
                let [y, cb, cr] = planes.unwrap();
                assert_eq!(y, source[..9_001]);
                assert_eq!(cb, source[9_001..9_502]);
                assert_eq!(cr, source[9_502..]);
            } else {
                assert!(planes.is_err());
            }
        }
    }

    #[test]
    fn direct_download_releases_only_its_own_registrations_on_every_exit() {
        use std::cell::{Cell, RefCell};
        use super::{c_uint, c_void, HostPin};
        thread_local! {
            static ACTIVE: RefCell<Vec<usize>> = const { RefCell::new(Vec::new()) };
            static ATTEMPTS: Cell<usize> = const { Cell::new(0) };
            static RELEASES: Cell<usize> = const { Cell::new(0) };
            static PIN_ERROR: Cell<i32> = const { Cell::new(0) };
            static RELEASE_ERROR: Cell<bool> = const { Cell::new(false) };
        }
        unsafe extern "C" fn register(p: *mut c_void, _: usize, _: c_uint) -> i32 {
            let n = ATTEMPTS.get();
            ATTEMPTS.set(n + 1);
            // The second plane: 2 = CUDA cannot lock it (pageable copy), 999 = a device fault.
            if n == 1 && PIN_ERROR.get() != 0 { return PIN_ERROR.get(); }
            ACTIVE.with_borrow_mut(|v| v.push(p as usize));
            0
        }
        unsafe extern "C" fn unregister(p: *mut c_void) -> i32 {
            RELEASES.set(RELEASES.get() + 1);
            if RELEASE_ERROR.replace(false) { return 999; }
            ACTIVE.with_borrow_mut(|v| {
                if let Some(i) = v.iter().position(|&v| v == p as usize) {
                    v.remove(i);
                    0
                } else { 713 }
            })
        }
        for (ready, copies, late_error, pin_error) in [
            (false, 0, false, 0), (true, 0, false, 999), (true, 2, false, 0), (true, 3, false, 0),
            (true, 3, true, 0), (true, 3, false, 2),
        ] {
            // A fault stops at the second plane; a refusal leaves that plane pageable.
            let registered = match pin_error { 999 => 1, 2 => 2, _ => 3 };
            PIN_ERROR.set(pin_error);
            ATTEMPTS.set(0);
            RELEASES.set(0);
            RELEASE_ERROR.set(late_error);
            let mut n = 0;
            let result = super::receive_yuv_planes(
                Some(HostPin { register, unregister }),
                || Ok(std::array::from_fn(|_| vec![0; 1 << 20])),
                || {
                    assert_eq!(ACTIVE.with_borrow(Vec::len), registered, "register before waiting");
                    transfer(ready)
                },
                |plane, _| {
                    assert!(ready);
                    assert_eq!(ACTIVE.with_borrow(|v| v.contains(&(plane.as_ptr() as usize))), pin_error == 0 || n != 1);
                    n += 1;
                    transfer(copies == 3 || n < copies)
                },
            );
            assert_eq!(n, copies);
            assert_eq!(result.err(), (copies != 3 || late_error).then_some(super::DecodeError::Device));
            assert!(ACTIVE.with_borrow(Vec::is_empty));
            assert_eq!(RELEASES.get(), registered + usize::from(late_error));
        }
    }

    #[test]
    fn scale_factor_picks_nearest_power_of_two() {
        // 8192 px source: 1/2 for a 4096 Reference, 1/4 for a 2048 Fast.
        assert_eq!(scale_factor(8192, 4096), 1);
        assert_eq!(scale_factor(8192, 2048), 2);
        assert_eq!(scale_factor(8192, 1024), 3);
        // Non-power-of-two sources round to the nearest factor (no full decode).
        assert_eq!(scale_factor(8000, 4096), 1);
        assert_eq!(scale_factor(6000, 4096), 1);
        // Never upscale; clamp at 1/8.
        assert_eq!(scale_factor(3000, 4096), 0);
        assert_eq!(scale_factor(40000, 1000), 3);
    }

    /// The v0.9.2 SOF bail, CUDA-free. `decode_yuv` returns `Err(Unsupported)` for a gray / exotic-SOF
    /// JPEG *without* any pixel decode, because `decode_full_yuv` rejects at `sof_y_sampling` before
    /// touching the hardware unit (line ~450). `decode_yuv` itself needs a live NvjpegContext (CUDA),
    /// so this pins the exact parse gate that produces the None → Unsupported (and hence the restored
    /// cheap bail + no wasted RGBI decode); the end-to-end ON/OFF behaviour is the boot-verify's job.
    #[test]
    fn sof_y_sampling_bails_on_grayscale_but_sizes_color() {
        // Minimal grayscale JPEG header: SOI + SOF0 with ncomp = 1 → None (no chroma planes to size).
        let gray = [
            0xFF, 0xD8, // SOI
            0xFF, 0xC0, // SOF0
            0x00, 0x0B, // length = 11
            0x08, // precision
            0x00, 0x10, // height 16
            0x00, 0x10, // width 16
            0x01, // ncomp = 1  (grayscale)
            0x01, 0x11, 0x00, // component 0: id=1, 1×1, quant=0
        ];
        assert_eq!(sof_y_sampling(&gray), None, "grayscale SOF must bail (the decode_yuv Unsupported path)");

        // Minimal 4:2:0 color JPEG header: SOF0 with Y = 2×2 sampling, 1×1 chroma → Some((2, 2)).
        let color420 = [
            0xFF, 0xD8, // SOI
            0xFF, 0xC0, // SOF0
            0x00, 0x11, // length = 17
            0x08, // precision
            0x00, 0x10, // height 16
            0x00, 0x10, // width 16
            0x03, // ncomp = 3
            0x01, 0x22, 0x00, // Y : id=1, h=2 v=2, quant=0
            0x02, 0x11, 0x00, // Cb: id=2, 1×1
            0x03, 0x11, 0x00, // Cr: id=3, 1×1
        ];
        assert_eq!(sof_y_sampling(&color420), Some((2, 2)), "standard 4:2:0 SOF sizes to (2, 2)");
    }
}

#[cfg(test)]
mod routing_tests;
