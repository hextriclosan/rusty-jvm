//! Sizes of memory, as the options of the VM that take one spell them.

/// The value of an option such as `-Xss` or `-Xmx` in bytes, as HotSpot reads it: a number in
/// decimal, or in hexadecimal after `0x`, with an optional `k`, `m`, `g` or `t` suffix in either
/// case: `512k`, `1m`, `1048576`, `0x100000`, ... `None` for anything else, a size past what 64
/// bits hold included.
pub(crate) fn parse_memory_size(value: &str) -> Option<u64> {
    let (digits, radix) = match value.strip_prefix("0x").or(value.strip_prefix("0X")) {
        Some(hex) => (hex, 16),
        None => (value, 10),
    };
    let end = digits
        .find(|c: char| !c.is_digit(radix))
        .unwrap_or(digits.len());
    let (digits, suffix) = digits.split_at(end);
    if digits.is_empty() {
        return None;
    }
    let multiplier: u64 = match suffix {
        "" => 1,
        "k" | "K" => 1 << 10,
        "m" | "M" => 1 << 20,
        "g" | "G" => 1 << 30,
        "t" | "T" => 1 << 40,
        _ => return None,
    };
    u64::from_str_radix(digits, radix)
        .ok()?
        .checked_mul(multiplier)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn should_parse_sizes_as_hotspot_spells_them() {
        assert_eq!(parse_memory_size("1048576"), Some(1024 * 1024));
        assert_eq!(parse_memory_size("512k"), Some(512 * 1024));
        assert_eq!(parse_memory_size("512K"), Some(512 * 1024));
        assert_eq!(parse_memory_size("2m"), Some(2 * 1024 * 1024));
        assert_eq!(parse_memory_size("1G"), Some(1024 * 1024 * 1024));
        assert_eq!(parse_memory_size("1t"), Some(1 << 40));
        assert_eq!(parse_memory_size("0x100000"), Some(1024 * 1024));
        assert_eq!(parse_memory_size("0X1k"), Some(1024));
        assert_eq!(parse_memory_size("0x1b"), Some(27));
        assert_eq!(parse_memory_size("01m"), Some(1024 * 1024));
        assert_eq!(parse_memory_size("0"), Some(0));
        assert_eq!(parse_memory_size("18446744073709551615"), Some(u64::MAX));
    }

    #[test]
    fn should_reject_what_is_not_a_size() {
        assert_eq!(parse_memory_size(""), None);
        assert_eq!(parse_memory_size("k"), None);
        assert_eq!(parse_memory_size("0x"), None);
        assert_eq!(parse_memory_size("abc"), None);
        assert_eq!(parse_memory_size("1x"), None);
        assert_eq!(parse_memory_size("1kk"), None);
        assert_eq!(parse_memory_size("1.5m"), None);
        assert_eq!(parse_memory_size("-1m"), None);
        assert_eq!(parse_memory_size("+1m"), None);
        assert_eq!(parse_memory_size(" 1m"), None);
        assert_eq!(parse_memory_size("18446744073709551616"), None);
        assert_eq!(parse_memory_size("99999999999999999k"), None);
    }
}
