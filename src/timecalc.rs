//! Overflow-checked timestamp arithmetic shared by the text parsers.
//!
//! Every field of a timestamp is a number read from the file, so each
//! product and sum can leave the `i64` range. A wrapped sum (release
//! build) or a panic (checked build) is never what the caller wants: the
//! helper returns `None`, and the parser treats the line like any other
//! malformed timestamp.

/// `(h * 3600 + m * 60 + s) * unit`, or `None` when a step overflows.
///
/// `unit` is the number of output units in one second (`1_000_000` for
/// microseconds, `100` for centiseconds, a JACOsub `TIMERES`, ...).
pub(crate) fn hms_to_units(h: i64, m: i64, s: i64, unit: i64) -> Option<i64> {
    let from_hours = h.checked_mul(3600)?;
    let from_minutes = m.checked_mul(60)?;
    let seconds = from_hours.checked_add(from_minutes)?.checked_add(s)?;
    seconds.checked_mul(unit)
}

#[cfg(test)]
mod tests {
    use super::hms_to_units;

    #[test]
    fn plain_values() {
        assert_eq!(hms_to_units(1, 2, 3, 1_000_000), Some(3_723_000_000));
        assert_eq!(hms_to_units(0, 0, 1, 100), Some(100));
        assert_eq!(hms_to_units(0, -1, 0, 1_000_000), Some(-60_000_000));
    }

    #[test]
    fn overflow_is_none() {
        assert_eq!(hms_to_units(i64::MAX, 0, 0, 1), None);
        assert_eq!(hms_to_units(0, i64::MAX, 0, 1), None);
        assert_eq!(hms_to_units(0, 0, i64::MAX, 2), None);
        assert_eq!(hms_to_units(i64::MAX / 3600, 59, 60, 1), None);
        assert_eq!(hms_to_units(u32::MAX as i64, 0, 0, 1_000_000), None);
    }
}
