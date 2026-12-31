//! Shared numeric conversions that centralize narrowing casts.
//!
//! Rust's standard library provides no `TryFrom<f64>` for integer types, so
//! float-to-integer conversions live here behind saturating helpers rather than
//! repeating narrowing-cast lint suppressions across crates.

/// Convert `n` to `i64` with Rust's saturating `as` semantics: fractional
/// digits are truncated toward zero, values past the `i64` bounds saturate,
/// and `NaN` becomes `0`.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    reason = "Rust std has no TryFrom<f64> for i64; `as i64` truncates toward zero and saturates past the i64 bounds"
)]
pub fn f64_to_i64_saturating(n: f64) -> i64 {
    n as i64
}

/// Convert `n` to `u64` with Rust's saturating `as` semantics: negative values
/// and `NaN` saturate to `0`, fractional digits are truncated toward zero, and
/// values past `u64::MAX` saturate to `u64::MAX`.
#[must_use]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "Rust std has no TryFrom<f64> for u64; `as u64` saturates negative values to 0 and oversize values to u64::MAX"
)]
pub fn f64_to_u64_saturating(n: f64) -> u64 {
    n as u64
}

/// Convert `n` to `usize` with saturating semantics: negative values and `NaN`
/// saturate to `0`, fractional digits are truncated toward zero, and values
/// past `usize::MAX` saturate to `usize::MAX`.
#[must_use]
pub fn f64_to_usize_saturating(n: f64) -> usize {
    usize::try_from(f64_to_u64_saturating(n)).unwrap_or(usize::MAX)
}

/// Convert a `usize` count or offset to `u32`, saturating at `u32::MAX`.
#[must_use]
pub fn usize_to_u32_saturating(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}

/// Convert a `usize` slot or count to `i64`, saturating at `i64::MAX`.
#[must_use]
pub fn usize_to_i64_saturating(n: usize) -> i64 {
    i64::try_from(n).unwrap_or(i64::MAX)
}

#[cfg(test)]
mod tests {
    use super::{
        f64_to_i64_saturating, f64_to_u64_saturating, f64_to_usize_saturating,
        usize_to_i64_saturating, usize_to_u32_saturating,
    };

    #[test]
    fn f64_to_i64_handles_bounds_and_specials() {
        assert_eq!(f64_to_i64_saturating(0.0), 0);
        assert_eq!(f64_to_i64_saturating(42.9), 42);
        assert_eq!(f64_to_i64_saturating(-42.9), -42);
        assert_eq!(f64_to_i64_saturating(f64::NAN), 0);
        assert_eq!(f64_to_i64_saturating(f64::INFINITY), i64::MAX);
        assert_eq!(f64_to_i64_saturating(f64::NEG_INFINITY), i64::MIN);
        assert_eq!(f64_to_i64_saturating(i64::MAX as f64), i64::MAX);
        assert_eq!(f64_to_i64_saturating(i64::MIN as f64), i64::MIN);
    }

    #[test]
    fn f64_to_u64_and_usize_saturate_at_bounds() {
        assert_eq!(f64_to_u64_saturating(-1.5), 0);
        assert_eq!(f64_to_u64_saturating(f64::NAN), 0);
        assert_eq!(f64_to_u64_saturating(f64::INFINITY), u64::MAX);
        assert_eq!(f64_to_u64_saturating(u64::MAX as f64), u64::MAX);
        assert_eq!(f64_to_usize_saturating(-5.0), 0);
        assert_eq!(f64_to_usize_saturating(f64::NAN), 0);
        assert_eq!(f64_to_usize_saturating(f64::INFINITY), usize::MAX);
        assert_eq!(f64_to_usize_saturating(12.7), 12);
    }

    #[test]
    fn usize_saturating_conversions() {
        assert_eq!(usize_to_u32_saturating(0), 0);
        assert_eq!(usize_to_u32_saturating(usize::MAX), u32::MAX);
        assert_eq!(usize_to_i64_saturating(0), 0);
        assert_eq!(usize_to_i64_saturating(usize::MAX), i64::MAX);
    }
}
