//! The roll's bounded GPU pages and physical slots. Keys are (folder number, row), not photo-view ids.
//! The view publishes its complete visible set before reserving cells; those cells are never evicted.
//! A reservation carries a serial: a late worker's upload is usable only while that serial still owns
//! the slot. The frontend validates reservations immediately before recording a prepared batch.

use crate::roll::Tier;
use anyhow::{ensure, Result};
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};

// Unique across every allocator, including replacement stores after a resize or tier change.
static NEXT_RESERVATION: AtomicU64 = AtomicU64::new(1);

/// The plan's budget is three screens, in square RGBA tier cells; no hidden full-library cache.
/// E.g. 1300 visible 128px cells: <=243.75 MiB (240 MiB after whole-page rounding).
/// 300 visible 256px cells: <=225 MiB (224 MiB after whole-page rounding).
pub const SCREEN_COPIES: u32 = 3;
/// Ordinary pages stop at 2048 square (16 MiB). If the device would run out of layers for a
/// visible screen, use larger pages just for that screen. Only whole pages are allocated.
pub const PAGE_SIDE: u32 = 2048;

#[derive(Clone, Copy, Debug)]
pub struct PageSpec {
    pub tier: Tier,
    pub side: u32,
    pub layers: u32,
    pub budget_bytes: u64,
}
impl PageSpec {
    pub fn for_view(tier: Tier, visible: u32, limits: &wgpu::Limits) -> Result<Self> {
        ensure!(visible > 0, "a roll page store needs a nonempty viewport");
        let wanted = visible.checked_mul(SCREEN_COPIES).ok_or_else(|| anyhow::anyhow!("roll budget overflow"))?;
        let max_cols = limits.max_texture_dimension_2d / tier.side();
        ensure!(max_cols > 0 && limits.max_texture_array_layers > 0, "roll tier exceeds texture limits");
        // The renderer may expose fewer array layers than the adapter supports. Its
        // actual 2D texture limit still lets a wide screen fit more slots in each layer.
        let min_per_layer = visible.div_ceil(limits.max_texture_array_layers);
        let screen_cols = f64::from(min_per_layer).sqrt().ceil() as u32;
        let page_cols = (PAGE_SIDE / tier.side()).max(screen_cols).min(max_cols);
        let cols = (f64::from(wanted).sqrt().floor() as u32).min(page_cols).max(1);
        let layers = (wanted / (cols * cols)).min(limits.max_texture_array_layers);
        let spec = Self {
            tier,
            side: cols * tier.side(),
            layers,
            budget_bytes: u64::from(wanted) * u64::from(tier.side()).pow(2) * 4,
        };
        ensure!(spec.capacity() >= visible, "device cannot hold one visible roll screen at this tier");
        Ok(spec)
    }
    /// Smallest whole square (or number of the original layers) holding the parked cells.
    /// Keeping the old side as an upper bound preserves the device's dimension and layer limits.
    pub fn for_cells(self, count: u32) -> Option<Self> {
        if count == 0 { return None; }
        let cols = (f64::from(count).sqrt().ceil() as u32).min(self.side / self.tier.side());
        let layers = count.div_ceil(cols * cols);
        Some(Self { side: cols * self.tier.side(), layers, ..self })
    }

    pub fn capacity(self) -> u32 {
        (self.side / self.tier.side()).pow(2) * self.layers
    }
    pub fn bytes(self) -> u64 {
        u64::from(self.side).pow(2) * u64::from(self.layers) * 4
    }
    pub fn origin(self, index: u32) -> wgpu::Origin3d {
        let cols = self.side / self.tier.side();
        let per = cols * cols;
        wgpu::Origin3d {
            x: index % cols * self.tier.side(),
            y: (index % per) / cols * self.tier.side(),
            z: index / per,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PhotoKey {
    pub folder: u32,
    pub row: u32,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Reservation {
    pub key: PhotoKey,
    pub index: u32,
    serial: u64,
}
struct Occupant {
    key: PhotoKey,
    rank: u64,
    serial: u64,
}

/// GPU-independent allocator; work depends on resident cells, never the library's total photo count.
pub struct SlotAllocator {
    slots: Vec<Option<Occupant>>,
    by_key: HashMap<PhotoKey, u32>,
    free: Vec<u32>,
    visible: HashSet<PhotoKey>,
    range: (u64, u64),
    // Farthest first; a newer serial breaks distance ties. Rebuilt once per viewport change.
    evict: BinaryHeap<(u64, u64, u32)>,
}
impl SlotAllocator {
    pub fn new(capacity: u32) -> Self {
        Self {
            slots: (0..capacity).map(|_| None).collect(),
            by_key: HashMap::new(),
            free: (0..capacity).rev().collect(),
            visible: HashSet::new(),
            range: (0, 0),
            evict: BinaryHeap::new(),
        }
    }
    pub fn len(&self) -> usize {
        self.by_key.len()
    }
    pub fn is_empty(&self) -> bool {
        self.by_key.is_empty()
    }
    pub fn capacity(&self) -> usize {
        self.slots.len()
    }
    /// Call once per changed viewport, BEFORE reserving its missing thumbnails. Ranks are in the
    /// current immutable roll order. On an order replacement, refresh resident ranks via `reorder`.
    pub fn set_view(&mut self, view: &[(PhotoKey, u64)]) {
        self.visible.clear();
        self.visible.extend(view.iter().map(|(k, _)| *k));
        self.range = (view.iter().map(|(_, r)| *r).min().unwrap_or(0), view.iter().map(|(_, r)| *r).max().unwrap_or(0));
        for &(key, rank) in view {
            if let Some(&at) = self.by_key.get(&key) {
                self.slots[at as usize].as_mut().unwrap().rank = rank;
            }
        }
        self.rebuild_eviction();
    }
    /// The caller supplies the new order's lookup; no scan of the whole Library happens here.
    /// Publish the view again with `set_view` afterward, before reserving: its rank range also changed.
    pub fn reorder(&mut self, mut rank: impl FnMut(PhotoKey) -> Option<u64>) {
        for i in 0..self.slots.len() {
            if let Some(s) = self.slots[i].as_mut() {
                if let Some(r) = rank(s.key) {
                    s.rank = r;
                } else {
                    self.by_key.remove(&s.key);
                    self.slots[i] = None;
                    self.free.push(i as u32);
                }
            }
        }
        self.rebuild_eviction();
    }
    fn distance(&self, rank: u64) -> u64 {
        self.range.0.saturating_sub(rank).max(rank.saturating_sub(self.range.1))
    }
    fn rebuild_eviction(&mut self) {
        self.evict = self
            .slots
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                let s = s.as_ref()?;
                (!self.visible.contains(&s.key)).then(|| (self.distance(s.rank), s.serial, i as u32))
            })
            .collect();
    }
    pub fn get(&self, key: PhotoKey) -> Option<Reservation> {
        let &index = self.by_key.get(&key)?;
        let s = self.slots[index as usize].as_ref()?;
        Some(Reservation { key, index, serial: s.serial })
    }
    /// A file change ends every outstanding upload for this cell.
    pub fn forget(&mut self, key: PhotoKey) {
        if let Some(index) = self.by_key.remove(&key) {
            self.slots[index as usize] = None;
            self.free.push(index);
            self.rebuild_eviction();
        }
    }
    pub fn is_current(&self, r: Reservation) -> bool {
        self.get(r.key) == Some(r)
    }
    /// None means all slots are visible, or every victim is nearer than this request. Leave it
    /// pending; never evict a visible cell or replace a nearer resident with a farther request.
    pub fn reserve(&mut self, key: PhotoKey, rank: u64) -> Option<Reservation> {
        if let Some(r) = self.get(key) {
            return Some(r);
        }
        let index = if let Some(i) = self.free.pop() {
            i
        } else {
            let victim = self.evict.pop()?;
            if victim.0 < self.distance(rank) {
                self.evict.push(victim);
                return None;
            }
            let (_, _, i) = victim;
            let old = self.slots[i as usize].take().unwrap();
            self.by_key.remove(&old.key);
            i
        };
        let serial = NEXT_RESERVATION
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |s| s.checked_add(1))
            .expect("roll reservation serial exhausted");
        self.slots[index as usize] = Some(Occupant { key, rank, serial });
        self.by_key.insert(key, index);
        if !self.visible.contains(&key) {
            self.evict.push((self.distance(rank), serial, index));
        }
        Some(Reservation { key, index, serial })
    }
}

pub struct PageStore {
    pub spec: PageSpec,
    pub slots: SlotAllocator,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}
impl PageStore {
    pub fn new(device: &wgpu::Device, tier: Tier, visible: u32) -> Result<Self> {
        let spec = PageSpec::for_view(tier, visible, &device.limits())?;
        Ok(Self::from_spec(device, spec))
    }
    pub fn from_spec(device: &wgpu::Device, spec: PageSpec) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("roll page store"),
            size: wgpu::Extent3d {
                width: spec.side,
                height: spec.side,
                depth_or_array_layers: spec.layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        Self { spec, slots: SlotAllocator::new(spec.capacity()), texture, view }
    }
    pub fn texture(&self) -> &wgpu::Texture {
        &self.texture
    }
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }
    /// Texture coordinates enclose the uploaded image, not unused texels in the slot. Sampling clamps
    /// to half a texel inside these edges, so adjacent cells cannot bleed through linear filtering.
    /// The caller tracks landed state per reservation and must not show pixels before its copy lands.
    pub fn image_uv(&self, r: Reservation, size: [u32; 2]) -> Option<[f32; 4]> {
        if !self.slots.is_current(r) || size.iter().any(|&v| v == 0 || v > self.spec.tier.side()) {
            return None;
        }
        let o = self.spec.origin(r.index);
        let p = self.spec.side as f32;
        Some([o.x as f32 / p, o.y as f32 / p, (o.x + size[0]) as f32 / p, (o.y + size[1]) as f32 / p])
    }
}

/// Complete badge artwork, in straight-alpha display-space RGBA. The frontend supplies its existing
/// flag/reject and rating-chip rendering, including background, not a second set of engine-drawn icons.
pub struct BadgeImage<'a> {
    pub size: [u32; 2],
    pub logical_size: [f32; 2],
    pub rgba: &'a [u8],
}
/// Flag, reject, rating 1..5, file date and cloud. Keep every atlas table at this count.
pub const GLYPH_COUNT: usize = 9;
/// A rendered drawing's physical bounds and original logical size.
pub struct RenderedGlyph {
    pub origin: [u32; 2],
    pub size: [u32; 2],
    pub logical_size: [f32; 2],
}
/// Nine entries. Rebuild only when theme/display colour/scale changes.
pub struct GlyphPage {
    bytes: u64,
    pub(crate) view: wgpu::TextureView,
    pub(crate) rects: wgpu::Buffer,
}
impl GlyphPage {
    pub fn bytes(&self) -> u64 { self.bytes }
    /// Premultiplied badge drawings from the display renderer. The pass
    /// copies their pixels directly at the scale at which the renderer draws them.
    pub fn from_rendered(device: &wgpu::Device, sheet: &wgpu::Texture, glyphs: [RenderedGlyph; GLYPH_COUNT]) -> Self {
        use wgpu::util::DeviceExt;
        let entries: [[f32; 8]; GLYPH_COUNT] = glyphs.map(|g| {
            [g.origin[0] as f32, g.origin[1] as f32, 0., 0.,
             g.logical_size[0], g.logical_size[1], g.size[0] as f32, g.size[1] as f32]
        });
        Self {
            bytes: u64::from(sheet.width()) * u64::from(sheet.height()) * 4 + (GLYPH_COUNT * 32) as u64,
            view: sheet.create_view(&Default::default()),
            rects: device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("roll rendered badge rectangles"),
                contents: bytemuck::cast_slice(&entries),
                usage: wgpu::BufferUsages::UNIFORM,
            }),
        }
    }
    pub fn new(device: &wgpu::Device, queue: &wgpu::Queue, badges: [BadgeImage<'_>; GLYPH_COUNT]) -> Result<Self> {
        use wgpu::util::DeviceExt;
        let width = badges
            .iter()
            .try_fold(0u32, |n, b| n.checked_add(b.size[0].checked_add(2)?))
            .ok_or_else(|| anyhow::anyhow!("glyph page too wide"))?;
        let height = badges
            .iter()
            .map(|b| b.size[1])
            .max()
            .unwrap()
            .checked_add(2)
            .ok_or_else(|| anyhow::anyhow!("glyph page too tall"))?;
        ensure!(
            width <= device.limits().max_texture_dimension_2d && height <= device.limits().max_texture_dimension_2d,
            "glyph page exceeds device limits"
        );
        let mut pixels = vec![0u8; width as usize * height as usize * 4];
        let mut rects = [[0f32; 8]; GLYPH_COUNT];
        let mut x = 1;
        for (i, b) in badges.iter().enumerate() {
            ensure!(
                b.size.iter().all(|&v| v > 0) && b.logical_size.iter().all(|v| v.is_finite() && *v > 0.),
                "invalid badge dimensions"
            );
            ensure!(
                b.rgba.len() as u64 == u64::from(b.size[0]) * u64::from(b.size[1]) * 4,
                "badge byte length mismatch"
            );
            for y in 0..b.size[1] as usize {
                let dst = ((y + 1) * width as usize + x as usize) * 4;
                let src = y * b.size[0] as usize * 4;
                pixels[dst..dst + b.size[0] as usize * 4].copy_from_slice(&b.rgba[src..src + b.size[0] as usize * 4]);
            }
            rects[i] = [
                x as f32 / width as f32,
                1. / height as f32,
                (x + b.size[0]) as f32 / width as f32,
                (1 + b.size[1]) as f32 / height as f32,
                b.logical_size[0],
                b.logical_size[1],
                0.,
                0.,
            ];
            x += b.size[0] + 2;
        }
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("roll glyph page"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        // One tiny write when artwork changes; thumbnails use staged batches, never this path.
        queue.write_texture(
            tex.as_image_copy(),
            &pixels,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(width * 4),
                rows_per_image: Some(height),
            },
            tex.size(),
        );
        let rects = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("roll glyph rects"),
            contents: bytemuck::cast_slice(&rects),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        Ok(Self {
            bytes: u64::from(tex.width()) * u64::from(tex.height()) * 4 + (GLYPH_COUNT * 32) as u64,
            view: tex.create_view(&Default::default()),
            rects,
        })
    }
    pub(crate) fn empty(device: &wgpu::Device) -> Self {
        let tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("roll empty glyph page"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            bytes: u64::from(tex.width()) * u64::from(tex.height()) * 4 + (GLYPH_COUNT * 32) as u64,
            view: tex.create_view(&Default::default()),
            rects: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("roll empty glyph rects"),
                size: (GLYPH_COUNT * 32) as u64,
                usage: wgpu::BufferUsages::UNIFORM,
                mapped_at_creation: false,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn key(n: u32) -> PhotoKey {
        PhotoKey { folder: n / 150, row: n % 150 }
    }
    /// Falsifiers: include visible entries in rebuild_eviction; change max-distance eviction to nearest.
    #[test]
    fn visible_slots_survive_and_the_farthest_goes_first() {
        let mut a = SlotAllocator::new(5);
        for r in [0, 10, 11, 12, 30] {
            a.reserve(key(r), u64::from(r)).unwrap();
        }
        let kept = [a.get(key(0)).unwrap(), a.get(key(11)).unwrap()];
        a.set_view(&[(key(0), 0), (key(11), 11)]);
        a.reserve(key(13), 13).unwrap();
        assert!(a.get(key(30)).is_none());
        for n in 40..100 {
            assert!(a.reserve(key(n), u64::from(n)).is_none(), "farther requests keep nearer residents");
        }
        assert!(kept.iter().all(|&r| a.is_current(r)));
        a.set_view(
            &(0..5)
                .map(|n| {
                    let k = key(100 + n);
                    (k, u64::from(100 + n))
                })
                .collect::<Vec<_>>(),
        );
        for n in 100..105 {
            a.reserve(key(n), u64::from(n)).unwrap();
        }
        // Revisit already-resident visible cells: the heap rebuild, as well as insertion, must pin.
        a.set_view(&(100..105).map(|n| (key(n), u64::from(n))).collect::<Vec<_>>());
        assert!(a.reserve(key(200), 200).is_none());
    }
    /// Falsifiers: allocator-local serials; omit the victim/request distance comparison.
    #[test]
    fn reservations_are_unique_across_stores_and_far_requests_do_not_displace_near_ones() {
        let mut a = SlotAllocator::new(3);
        let mut b = SlotAllocator::new(3);
        let old = a.reserve(key(10), 10).unwrap();
        let new = b.reserve(key(10), 10).unwrap();
        assert_ne!(old, new);
        assert!(!b.is_current(old));
        b.reserve(key(9), 9).unwrap();
        b.reserve(key(11), 11).unwrap();
        b.set_view(&[(key(10), 10)]);
        let before = [b.get(key(9)).unwrap(), new, b.get(key(11)).unwrap()];
        for rank in [12, 100, 10000] {
            assert!(b.reserve(key(rank), u64::from(rank)).is_none());
        }
        assert!(before.iter().all(|r| b.is_current(*r)));
        assert!(b.reserve(key(8), 10).is_some(), "declined requests did not consume the victim heap");
    }
    #[test]
    fn the_view_can_outgrow_a_standard_page_on_the_window_device() {
        let offered = wgpu::Limits { max_texture_dimension_2d: 8192, ..crate::app_base_limits() };
        let limits = crate::app_device_limits(&offered);
        let spec = PageSpec::for_view(Tier::Large, 4_200, &limits).unwrap();
        assert_eq!(spec.side, 5 * Tier::Large.side());
        assert!(spec.layers <= limits.max_texture_array_layers);
        assert!(spec.capacity() >= 4_200 && spec.bytes() <= spec.budget_bytes);
    }

    #[test]
    fn a_large_view_uses_the_array_layers_its_device_offers() {
        let limits = wgpu::Limits { max_texture_array_layers: 512, ..crate::app_base_limits() };
        let spec = PageSpec::for_view(Tier::Large, 4_200, &limits).unwrap();
        assert!(spec.capacity() >= 4_200);
        assert_eq!(spec.layers, limits.max_texture_array_layers);
        assert!(spec.bytes() <= spec.budget_bytes);
    }

    /// Falsifier: increase SCREEN_COPIES to 4: Medium/Large/Year exceed the three-screen byte contract;
    /// Small rounds to the same page count, so its assertions alone cannot catch this mutation.
    /// Every viewport pins its whole screen before any allocation; a 300,000-photo traversal stays bounded.
    #[test]
    fn three_screen_budget_holds_across_three_hundred_thousand_photos() {
        for tier in Tier::ALL {
            let spec = PageSpec::for_view(tier, 100, &crate::app_base_limits()).unwrap();
            assert!(spec.bytes() <= 300 * u64::from(tier.side()).pow(2) * 4);
            assert!(spec.layers <= crate::app_base_limits().max_texture_array_layers);
            let mut a = SlotAllocator::new(spec.capacity());
            for first in (0..300_000).step_by(100) {
                let view: Vec<_> = (first..first + 100).map(|n| (key(n), u64::from(n))).collect();
                a.set_view(&view);
                for &(k, r) in &view {
                    a.reserve(k, r).unwrap();
                }
                assert!(view.iter().all(|&(k, _)| a.get(k).is_some()));
                assert!(a.len() <= spec.capacity() as usize);
            }
        }
    }
}
