use crate::vm::error::Result;

/// `java.lang.Float.floatToRawIntBits(F)I`
pub(crate) fn float_to_raw_int_bits(value: f32) -> Result<i32> {
    Ok(value.to_bits() as i32)
}

/// `java.lang.Float.intBitsToFloat(I)F`
///
/// The `float` that has the bits of `value`, whatever they are: a NaN keeps the bits it came
/// with.
pub(crate) fn int_bits_to_float(value: i32) -> Result<f32> {
    Ok(f32::from_bits(value as u32))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_give_the_float_of_the_bits() {
        assert_eq!(int_bits_to_float(0x3fc0_0000).unwrap(), 1.5);
        assert_eq!(int_bits_to_float(0).unwrap().to_bits(), 0);
        // the sign bit alone is the negative zero
        let negative_zero = int_bits_to_float(i32::MIN).unwrap();
        assert!(negative_zero == 0.0 && negative_zero.is_sign_negative());
        assert_eq!(int_bits_to_float(0x7f80_0000).unwrap(), f32::INFINITY);
        assert_eq!(
            int_bits_to_float(0xff80_0000_u32 as i32).unwrap(),
            f32::NEG_INFINITY
        );
        assert_eq!(int_bits_to_float(1).unwrap(), f32::from_bits(1));
        assert_eq!(int_bits_to_float(0x7f7f_ffff).unwrap(), f32::MAX);
    }

    #[test]
    fn should_give_back_the_bits_it_was_given() {
        // a NaN with bits of its own among them
        for bits in [
            0x7fc0_0000_u32,
            0x7fc1_2345,
            0xffc0_0001,
            0x8000_0001,
            0x1234_5678,
        ] {
            let float = int_bits_to_float(bits as i32).unwrap();
            assert_eq!(float_to_raw_int_bits(float).unwrap(), bits as i32);
        }
        assert!(int_bits_to_float(0x7fc1_2345).unwrap().is_nan());
    }
}
