pub(crate) mod immediate;
mod multithreaded;
#[cfg(all(
    not(any(target_arch = "asmjs", target_arch = "wasm32")),
    feature = "rayon"
))]
mod rayon;

use crate::decoder::{choose_color_convert_func, ColorTransform};
use crate::error::Result;
use crate::parser::{Component, Dimensions};
use crate::upsampler::Upsampler;

use alloc::sync::Arc;
use alloc::vec::Vec;
use core::cell::RefCell;

pub struct RowData {
    pub index: usize,
    pub component: Component,
    pub quantization_table: Arc<[u16; 64]>,
}

impl RowData {
    fn allocate_plane(&self) -> Result<Vec<u8>> {
        let c = &self.component;
        let width = crate::allocation::product(c.block_size.width.into(), c.dct_scale)?;
        let height = crate::allocation::product(c.block_size.height.into(), c.dct_scale)?;
        crate::allocation::filled(crate::allocation::product(width, height)?, 0, "component plane")
    }
}

pub trait Worker {
    fn start(&mut self, row_data: RowData) -> Result<()>;
    /// A synchronous worker returns the consumed coefficients to the scan reader.
    /// A worker that queued them retains ownership until its task completes.
    fn append_row(&mut self, row: (usize, Vec<i16>)) -> Result<Option<Vec<i16>>>;
    fn get_result(&mut self, index: usize) -> Result<Vec<u8>>;
    /// Default implementation for spawning multiple tasks.
    fn append_rows(&mut self, row: &mut dyn Iterator<Item = Result<(usize, Vec<i16>)>>) -> Result<()> {
        for item in row {
            drop(self.append_row(item?)?);
        }
        Ok(())
    }
}

#[allow(dead_code)]
pub enum PreferWorkerKind {
    Immediate,
    Multithreaded,
}

#[derive(Default)]
pub struct WorkerScope {
    inner: core::cell::RefCell<Option<WorkerScopeInner>>,
}

enum WorkerScopeInner {
    #[cfg(all(
        not(any(target_arch = "asmjs", target_arch = "wasm32")),
        feature = "rayon"
    ))]
    Rayon(Box<rayon::Scoped>),
    #[cfg(not(any(target_arch = "asmjs", target_arch = "wasm32")))]
    Multithreaded(multithreaded::MpscWorker),
    Immediate(immediate::ImmediateWorker),
}

impl WorkerScope {
    pub fn with<T>(with: impl FnOnce(&Self) -> T) -> T {
        with(&WorkerScope {
            inner: RefCell::default(),
        })
    }

    pub fn get_or_init_worker<T>(
        &self,
        prefer: PreferWorkerKind,
        f: impl FnOnce(&mut dyn Worker) -> T,
    ) -> T {
        let mut inner = self.inner.borrow_mut();
        let inner = inner.get_or_insert_with(move || match prefer {
            #[cfg(all(
                not(any(target_arch = "asmjs", target_arch = "wasm32")),
                feature = "rayon"
            ))]
            PreferWorkerKind::Multithreaded => WorkerScopeInner::Rayon(Default::default()),
            #[allow(unreachable_patterns)]
            #[cfg(not(any(target_arch = "asmjs", target_arch = "wasm32")))]
            PreferWorkerKind::Multithreaded => WorkerScopeInner::Multithreaded(Default::default()),
            _ => WorkerScopeInner::Immediate(Default::default()),
        });

        f(match &mut *inner {
            #[cfg(all(
                not(any(target_arch = "asmjs", target_arch = "wasm32")),
                feature = "rayon"
            ))]
            WorkerScopeInner::Rayon(worker) => worker.as_mut(),
            #[cfg(not(any(target_arch = "asmjs", target_arch = "wasm32")))]
            WorkerScopeInner::Multithreaded(worker) => worker,
            WorkerScopeInner::Immediate(worker) => worker,
        })
    }
}

pub fn compute_image_parallel(
    components: &[Component],
    data: Vec<Vec<u8>>,
    output_size: Dimensions,
    color_transform: ColorTransform,
    stop: Option<&core::sync::atomic::AtomicBool>,
) -> Result<Vec<u8>> {
    #[cfg(all(not(any(target_arch = "asmjs", target_arch = "wasm32")), feature = "rayon"))]
    {
        #[cfg(feature = "allocation-test-probe")]
        if crate::allocation_probe::PARALLEL.get() == Some(false) {
            return compute_image_serial(components, data, output_size, color_transform, stop);
        }
        return rayon::compute_image_parallel(components, data, output_size, color_transform, stop);
    }

    #[allow(unreachable_code)]
    compute_image_serial(components, data, output_size, color_transform, stop)
}

fn compute_image_serial(
    components: &[Component],
    data: Vec<Vec<u8>>,
    output_size: Dimensions,
    color_transform: ColorTransform,
    stop: Option<&core::sync::atomic::AtomicBool>,
) -> Result<Vec<u8>> {
    let color_convert_func = choose_color_convert_func(components.len(), color_transform)?;
    let upsampler = Upsampler::new(components, output_size.width, output_size.height)?;
    let line_size = usize::from(output_size.width) * components.len();
    let mut image = crate::allocation::filled(
        crate::allocation::product(line_size, output_size.height.into())?, 0, "packed output",
    )?;
    let mut buffers = upsampler.line_buffers()?;
    for (row, line) in image.chunks_mut(line_size).enumerate() {
        crate::decoder::check_stop(stop)?;
        upsampler.upsample_and_interleave_row(
            &data, row, output_size.width.into(), line, color_convert_func, &mut buffers,
        );
    }
    Ok(image)
}
