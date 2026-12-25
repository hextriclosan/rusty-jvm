use crate::vm::error::Result;
use crate::vm::heap::heap::HEAP;
use rand::rngs::SysRng;
use rand::TryRng;

/// `sun.security.provider.NativeSeedGenerator.nativeGenerateSeed([B)Z`
pub(crate) fn native_generate_seed(byte_array_ref: i32) -> Result<bool> {
    let mut seed = vec![0; HEAP.get_array_byte_len(byte_array_ref)?];
    SysRng.try_fill_bytes(&mut seed)?;
    HEAP.set_array_bytes(byte_array_ref, 0, &seed)?;
    Ok(true)
}
