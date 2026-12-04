//! Safety rules for writing values that go beyond the official client's behaviour.

use wism_model::convert::{BinaryWidth, ConvertError, Converter, DateTimeKind, Numeric16Kind};

#[expect(
    clippy::needless_pass_by_value,
    reason = "reads like `enc(Converter::X, input)`"
)]
fn enc(c: Converter, input: &str) -> Result<Vec<u8>, ConvertError> {
    c.encode(input)
}

#[test]
fn numeric16_refuses_values_that_do_not_fit_instead_of_wrapping() {
    assert!(enc(Converter::Numeric16(Numeric16Kind::Ss10), "4000").is_err());
    assert!(enc(Converter::Numeric16(Numeric16Kind::Us), "-1").is_err());
    assert!(enc(Converter::Numeric16(Numeric16Kind::Uc), "300").is_err());
    assert!(
        enc(Converter::Numeric16(Numeric16Kind::Ss), "-32768").is_err(),
        "0x8000 means not available"
    );
    assert_eq!(
        enc(Converter::Numeric16(Numeric16Kind::Ss), "-32767").unwrap(),
        vec![0x80, 0x01]
    );
    assert_eq!(
        enc(Converter::Numeric16(Numeric16Kind::Us), "65535").unwrap(),
        vec![0xFF, 0xFF]
    );
}

#[test]
fn numeric32_refuses_the_no_value_marker() {
    assert!(
        enc(Converter::Numeric32, "2147516416").is_err(),
        "0x80008000"
    );
    assert_eq!(
        enc(Converter::Numeric32, "2147516417").unwrap(),
        vec![0x80, 0x00, 0x80, 0x01]
    );
}

#[test]
fn numbers_must_be_plain_decimal_notation() {
    for bad in ["2_1.5", "+5", " 5", "5 ", "1e2", "21,5", "", "-", "."] {
        assert!(
            enc(Converter::Numeric16(Numeric16Kind::Ss10), bad).is_err(),
            "{bad:?} accepted"
        );
    }
    assert!(enc(Converter::Numeric16(Numeric16Kind::Ss10), "-21.5").is_ok());
}

#[test]
fn huge_inputs_are_rejected_not_overflowed() {
    assert!(
        enc(
            Converter::Numeric16(Numeric16Kind::Sspr),
            "9223372036854775807"
        )
        .is_err()
    );
    assert!(enc(Converter::Timespan, "3000000").is_err());
    assert!(enc(Converter::Timespan, "70000.00:00").is_err());
    assert!(enc(Converter::DateTime(DateTimeKind::Date), "01.01.99999").is_err());
}

#[test]
fn binary_bit_outside_the_word_is_an_error() {
    let c = Converter::BinaryReadOnly {
        width: BinaryWidth::Word,
        bit: Some(16),
        on_value: 1,
    };
    assert!(c.decode(&[0, 1]).is_err());
}

#[test]
fn seconds_are_validated() {
    assert!(enc(Converter::Bm2Time, "12:30:99").is_err());
    assert!(enc(Converter::Timespan, "1.02:03:75").is_err());
}

#[test]
fn empty_time_program_slots_are_recognised_by_value() {
    assert_eq!(
        enc(Converter::Timeprog, "06:00-10:00;0:00-0:00;0:00-00:00").unwrap(),
        vec![0x18, 0x28, 0x80, 0x80, 0x80, 0x80]
    );
}

#[test]
fn text_that_does_not_fit_is_rejected() {
    let c = Converter::UnicodeText { telegrams: 15 };
    assert!(c.encode("a text longer than fifteen").is_err());
    assert_eq!(c.encode("ab").unwrap().len(), 30);
}
