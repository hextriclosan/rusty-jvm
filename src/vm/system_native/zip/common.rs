pub const DEFAULT_WINDOW_BITS: i32 = 15;

/// The `len` bytes from `off` of the direct buffer at `address`.
///
/// # Safety
///
/// The buffer must have these bytes and must stay as long as the result is used.
pub(super) unsafe fn direct_bytes<'a>(address: i64, off: i32, len: i32) -> &'a [u8] {
    if len <= 0 {
        return &[]; // the address can be zero then
    }
    std::slice::from_raw_parts((address as *const u8).add(off as usize), len as usize)
}
