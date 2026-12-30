use crate::vm::error::Result;
use crate::vm::heap::heap::HEAP;
use crate::vm::system_native::zip::common::direct_bytes;
use crc32fast::Hasher;

/// `java.util.zip.CRC32.update(II)I`, with the low byte of `byte`
pub(crate) fn update(crc: i32, byte: i32) -> Result<i32> {
    Ok(next(crc, &[byte as u8]))
}

/// `java.util.zip.CRC32.updateBytes0(I[BII)I`
pub(crate) fn updatebytes0(crc: i32, byte_array_ref: i32, off: i32, len: i32) -> Result<i32> {
    let bytes = HEAP.get_array_bytes(byte_array_ref, off as usize, len as usize)?;
    Ok(next(crc, &bytes))
}

/// `java.util.zip.CRC32.updateByteBuffer0(IJII)I`
pub(crate) fn update_byte_buffer0(crc: i32, address: i64, off: i32, len: i32) -> Result<i32> {
    // SAFETY: the JDK checks the bounds of the direct buffer, and keeps it until this returns.
    Ok(next(crc, unsafe { direct_bytes(address, off, len) }))
}

/// The checksum of what `crc` is of and then of `bytes`.
fn next(crc: i32, bytes: &[u8]) -> i32 {
    let mut hasher = Hasher::new_with_initial(crc as u32);
    hasher.update(bytes);
    hasher.finalize() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_go_on_from_a_checksum() {
        // the value that each definition of CRC-32 gives for these bytes
        let expected = 0xCBF4_3926_u32 as i32;
        assert_eq!(next(0, b"123456789"), expected);
        assert_eq!(next(next(0, b"1234"), b"56789"), expected);

        let byte_by_byte = b"123456789"
            .iter()
            .fold(0, |crc, &byte| update(crc, byte as i32).unwrap());
        assert_eq!(byte_by_byte, expected);
        // only the low byte counts
        assert_eq!(update(0, 0x131).unwrap(), next(0, b"1"));
    }

    #[test]
    fn should_read_a_part_of_a_direct_buffer() {
        let bytes = b"__123456789__";
        let crc = update_byte_buffer0(0, bytes.as_ptr() as i64, 2, 9).unwrap();
        assert_eq!(crc as u32, 0xCBF4_3926);
        assert_eq!(update_byte_buffer0(7, 0, 0, 0).unwrap(), 7);
    }
}
