use crate::vm::error::Result;
use crate::vm::heap::heap::HEAP;
use crate::vm::system_native::zip::common::direct_bytes;
use adler2::Adler32;

/// `java.util.zip.Adler32.update(II)I`, with the low byte of `byte`
pub(crate) fn update(adler: i32, byte: i32) -> Result<i32> {
    Ok(next(adler, &[byte as u8]))
}

/// `java.util.zip.Adler32.updateBytes(I[BII)I`
pub(crate) fn update_bytes(adler: i32, byte_array_ref: i32, off: i32, len: i32) -> Result<i32> {
    let bytes = HEAP.get_array_bytes(byte_array_ref, off as usize, len as usize)?;
    Ok(next(adler, &bytes))
}

/// `java.util.zip.Adler32.updateByteBuffer(IJII)I`
pub(crate) fn update_byte_buffer(adler: i32, address: i64, off: i32, len: i32) -> Result<i32> {
    // SAFETY: the JDK checks the bounds of the direct buffer, and keeps it until this returns.
    Ok(next(adler, unsafe { direct_bytes(address, off, len) }))
}

/// The checksum of what `adler` is of and then of `bytes`.
fn next(adler: i32, bytes: &[u8]) -> i32 {
    let mut sum = Adler32::from_checksum(adler as u32);
    sum.write_slice(bytes);
    sum.checksum() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_go_on_from_a_checksum() {
        // the checksum of no bytes is 1
        let expected = 0x091E_01DE;
        assert_eq!(next(1, b"123456789"), expected);
        assert_eq!(next(next(1, b"1234"), b"56789"), expected);

        let byte_by_byte = b"123456789"
            .iter()
            .fold(1, |adler, &byte| update(adler, byte as i32).unwrap());
        assert_eq!(byte_by_byte, expected);
    }

    #[test]
    fn should_read_a_part_of_a_direct_buffer() {
        let bytes = b"__123456789__";
        let adler = update_byte_buffer(1, bytes.as_ptr() as i64, 2, 9).unwrap();
        assert_eq!(adler, 0x091E_01DE);
        assert_eq!(update_byte_buffer(7, 0, 0, 0).unwrap(), 7);
    }
}
