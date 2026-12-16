//! Picture and marker buffers return the same I/O memory error as a fallible input reader.
use crate::error::{Error, Result};
use std::io::ErrorKind;

fn no_memory() -> Error {
    Error::Io(ErrorKind::OutOfMemory.into())
}

pub(crate) fn product(a: usize, b: usize) -> Result<usize> {
    a.checked_mul(b).ok_or_else(no_memory)
}

#[cfg(feature = "allocation-test-probe")]
fn check_reservation(site: &'static str) -> Result<()> {
    if let Some((name, skip)) = crate::allocation_probe::FAIL.get() {
        if name == site {
            if skip == 0 {
                crate::allocation_probe::FAIL.set(None);
                return Err(no_memory());
            }
            crate::allocation_probe::FAIL.set(Some((name, skip - 1)));
        }
    }
    Ok(())
}

pub(crate) fn reserve<T>(buffer: &mut Vec<T>, additional: usize, _site: &'static str) -> Result<()> {
    if additional <= buffer.capacity() - buffer.len() {
        return Ok(());
    }
    #[cfg(feature = "allocation-test-probe")]
    check_reservation(_site)?;
    buffer.try_reserve_exact(additional).map_err(|_| no_memory())
}

/// Let the allocator supply zeroed pages, avoiding a serial clear before parallel conversion.
#[cfg(not(feature = "platform_independent"))]
pub(crate) fn packed_output(len: usize) -> Result<Vec<u8>> {
    use std::alloc::{alloc_zeroed, Layout};

    if len == 0 {
        return Ok(Vec::new());
    }
    let layout = Layout::array::<u8>(len).map_err(|_| no_memory())?;
    #[cfg(feature = "allocation-test-probe")]
    check_reservation("packed output")?;
    // SAFETY: the nonempty layout is exactly that of a Vec<u8> of capacity len.
    // The global allocator initializes all len bytes to zero. Only a successful
    // allocation transfers ownership to the Vec, which frees it with that layout.
    #[allow(unsafe_code)]
    unsafe {
        let ptr = alloc_zeroed(layout);
        if ptr.is_null() {
            return Err(no_memory());
        }
        Ok(Vec::from_raw_parts(ptr, len, len))
    }
}

#[cfg(feature = "platform_independent")]
pub(crate) fn packed_output(len: usize) -> Result<Vec<u8>> {
    filled(len, 0, "packed output")
}

pub(crate) fn filled<T: Copy>(len: usize, value: T, site: &'static str) -> Result<Vec<T>> {
    let mut buffer = Vec::new();
    reserve(&mut buffer, len, site)?;
    buffer.resize(len, value);
    Ok(buffer)
}

pub(crate) fn copy<T: Copy>(data: &[T], site: &'static str) -> Result<Vec<T>> {
    let mut buffer = Vec::new();
    reserve(&mut buffer, data.len(), site)?;
    buffer.extend_from_slice(data);
    Ok(buffer)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packed_output_is_zeroed_and_rejects_invalid_layouts() {
        assert!(packed_output(0).unwrap().is_empty());
        assert_eq!(packed_output(257).unwrap(), [0; 257]);
        assert!(matches!(packed_output(usize::MAX), Err(Error::Io(io)) if io.kind() == ErrorKind::OutOfMemory));
    }

    #[test]
    fn size_and_capacity_overflow_return_memory_errors() {
        let overflow = product(usize::MAX, 2).unwrap_err();
        let capacity = reserve(&mut Vec::<u16>::new(), usize::MAX, "test").unwrap_err();
        for error in [overflow, capacity] {
            assert!(matches!(error, Error::Io(io) if io.kind() == ErrorKind::OutOfMemory));
        }
    }
}
