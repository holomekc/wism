//! How the official client reads decoded values during detection.
//!
//! The official client keeps every value as the text its converter produced and parses it
//! again where it needs a number. These helpers reproduce the parse rules on [`Value`], so
//! that, for example, a boolean never counts as an integer.

use std::collections::HashMap;

use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;

use crate::value::Value;

/// Decoded preflight values by (read bus address, info number).
pub type PreflightValues = HashMap<(u8, u16), Value>;

/// `int.TryParse(text, NumberStyles.Float, CultureInfo.InvariantCulture)`: integral numbers
/// that fit 32 bits; booleans and fractions do not parse.
pub fn as_int(value: &Value) -> Option<i32> {
    let number = as_decimal(value)?;
    if number.fract().is_zero() {
        number.to_i32()
    } else {
        None
    }
}

/// `decimal.TryParse(text, NumberStyles.Float, CultureInfo.InvariantCulture)`.
pub fn as_decimal(value: &Value) -> Option<Decimal> {
    match value {
        Value::Number(n) => Some(*n),
        Value::Bool(_) => None,
        Value::Text(t) => t
            .trim()
            .parse()
            .ok()
            .or_else(|| Decimal::from_scientific(t.trim()).ok()),
    }
}

/// Value as seen by conditions (`BusconfigWriter.GetDecimalValue`): a decimal, or a boolean as
/// 0/1.
pub fn condition_value(value: &Value) -> Option<Decimal> {
    match value {
        Value::Bool(b) => Some(Decimal::from(u8::from(*b))),
        other => as_decimal(other),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn integers_parse_like_int_try_parse() {
        assert_eq!(as_int(&Value::Number(Decimal::from(8))), Some(8));
        assert_eq!(as_int(&Value::Number(Decimal::new(80, 1))), Some(8));
        assert_eq!(as_int(&Value::Number(Decimal::new(85, 1))), None);
        assert_eq!(as_int(&Value::Number(Decimal::from(-3))), Some(-3));
        assert_eq!(
            as_int(&Value::Number(Decimal::from(5_000_000_000_i64))),
            None
        );
        assert_eq!(as_int(&Value::Bool(true)), None);
        assert_eq!(as_int(&Value::Text("12".into())), Some(12));
        assert_eq!(as_int(&Value::Text("12:30".into())), None);
    }

    #[test]
    fn condition_values_include_booleans() {
        assert_eq!(condition_value(&Value::Bool(true)), Some(Decimal::ONE));
        assert_eq!(condition_value(&Value::Bool(false)), Some(Decimal::ZERO));
        assert_eq!(
            condition_value(&Value::Number(Decimal::new(215, 1))),
            Some(Decimal::new(215, 1))
        );
        assert_eq!(condition_value(&Value::Text("01.02.2026".into())), None);
    }
}
