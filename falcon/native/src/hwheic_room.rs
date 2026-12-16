// Temporary buffers for one D3D11 decode and wgpu assembly. The two devices
// may live on different adapters, including on a hybrid laptop.
use super::*;
use windows::Win32::Graphics::Dxgi::IDXGIAdapter3;

struct Cards {
    assembly: IDXGIAdapter3,
    video: Option<IDXGIAdapter3>,
}

static CARDS: OnceLock<Cards> = OnceLock::new();

pub(super) fn identify(dev: &DecodeDevice, asm: &HeicAssembler) -> Option<()> {
    let assembly = crate::gpu_memory::device_adapter(asm.device())?;
    let video = dev.adapter()?;
    // Both interfaces are held for the lifetime of the lane. Query fresh budgets at admission.
    let a = unsafe { assembly.GetDesc1().ok()? }.AdapterLuid;
    let v = unsafe { video.GetDesc1().ok()? }.AdapterLuid;
    let distinct = (a.HighPart, a.LowPart) != (v.HighPart, v.LowPart);
    CARDS.set(Cards { assembly, video: distinct.then_some(video) }).ok()
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Need {
    pub host: u64,
    pub assembly: u64,
    pub video: u64,
}

pub(super) fn buffers(
    src: &TileSource,
    payload: falcon_hwdec::Payload,
    (ow, oh): (u32, u32),
    out: FinishOut,
) -> Option<Need> {
    // Sizes here are for the padded mosaic and the actual horizontal and vertical passes
    // in HeicAssembler::finish_out. Pass A is also the final buffer when height is unchanged.
    let (mw, mh) = src.mosaic;
    let dh = src.display.1;
    let area = |w: u32, h: u32| u64::from(w) * u64::from(h);
    let mosaic = area(mw, mh);
    let pixels = area(ow, oh);
    let rgb = mosaic.checked_mul(4)?;
    let nv12 = mosaic.checked_mul(3)? / 2;
    let a = area(ow, dh).checked_mul(4)?;
    let b = if oh == dh { 0 } else { pixels.checked_mul(4)? };
    let bands = falcon_gpu::band::plan(ow, oh, 4);
    let mapped = area(ow, bands.rows).checked_mul(if bands.is_whole() { 4 } else { 8 })?;
    let output = pixels.checked_mul(out.bytes_per_px() as u64)?;

    // Pending queue writes can keep every uploaded tile until the finish submit.
    // Allow a padded pitch for both planes, the D3D staging texture and one CPU copy.
    let pitch = u64::from(src.tile_w).next_multiple_of(256);
    let tile = pitch.checked_mul(u64::from(src.tile_h))?.checked_mul(3)? / 2;
    let count = area(src.rows, src.cols);
    let uploads = tile.checked_mul(count)?;
    let scratch = falcon_hwdec::tile_scratch(payload.largest, src.params.length_size)?;
    let host = [
        payload.bytes,
        count.checked_mul(std::mem::size_of::<Vec<u8>>() as u64)?,
        tile.checked_mul(2)?,
        uploads,
        scratch,
        output,
        mapped,
    ]
    .into_iter()
    .try_fold(0u64, u64::checked_add)?;
    let assembly = [nv12, rgb, a, b, mapped, uploads].into_iter().try_fold(0u64, u64::checked_add)?;
    let video = tile.checked_mul(u64::from(SURFACES) + 1)?.checked_add(payload.largest)?;
    Some(Need { host, assembly, video })
}

// Hold estimates across simultaneous preflights, including before any allocation
// appears in DXGI. A fresh query also sees idle pooled sessions and other users.
static HELD: Mutex<(u64, u64)> = Mutex::new((0, 0));
pub(super) struct Grant(u64, u64);
impl Drop for Grant {
    fn drop(&mut self) {
        let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
        held.0 -= self.0;
        held.1 -= self.1;
    }
}

pub(super) fn reserve(need: Need) -> Option<Grant> {
    let cards = CARDS.get()?;
    let mut held = HELD.lock().unwrap_or_else(|e| e.into_inner());
    let (assembly, video) = if let Some(v) = &cards.video {
        if held.1.checked_add(need.video)? > crate::gpu_memory::local_room(v)? {
            return None;
        }
        (need.assembly, need.video)
    } else {
        (need.assembly.checked_add(need.video)?, 0)
    };
    let free = crate::gpu_memory::local_room(&cards.assembly)?;
    #[cfg(test)]
    let free = free.min(round277::CARD_LIMIT.get());
    if held.0.checked_add(assembly)? > free {
        return None;
    }
    held.0 += assembly;
    held.1 += video;
    Some(Grant(assembly, video))
}

#[cfg(test)]
pub(super) fn held() -> (u64, u64) {
    *HELD.lock().unwrap()
}
