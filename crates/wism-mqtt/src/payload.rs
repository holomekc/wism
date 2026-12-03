//! Language-neutral MQTT payloads of WOLF values.

use wism_model::value::Value;

pub fn of(value: &Value) -> String {
    match value {
        Value::Number(n) => n.normalize().to_string(),
        Value::Bool(b) => if *b { "1" } else { "0" }.to_owned(),
        Value::Text(t) => t.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rust_decimal::Decimal;

    #[test]
    fn payloads() {
        assert_eq!(of(&Value::Number(Decimal::new(2150, 2))), "21.5");
        assert_eq!(of(&Value::Number(Decimal::new(-30, 0))), "-30");
        assert_eq!(of(&Value::Number(Decimal::new(64135, 0))), "64135");
        assert_eq!(of(&Value::Bool(true)), "1");
        assert_eq!(of(&Value::Bool(false)), "0");
        assert_eq!(of(&Value::Text("12:30".into())), "12:30");
    }
}
