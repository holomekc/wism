//! Values that span several telegrams (32-bit counters, dates, mixer state) arrive in pieces:
//! a push carries only the telegrams that changed. The cache keeps the last word of every
//! telegram so a value can be decoded once all of its telegrams are known.

use wism_model::telegrams::TelegramCache;

#[test]
fn assembles_a_value_from_telegrams_received_at_different_times() {
    let mut cache = TelegramCache::default();
    // Burner starts: high word (553) and low word (552)
    assert!(cache.update((0x08, None), 552, Some(0xFA87)));
    assert_eq!(
        cache.bytes((0x08, None), &[553, 552]),
        None,
        "high word still missing"
    );
    assert!(cache.update((0x08, None), 553, Some(0x0000)));
    assert_eq!(
        cache.bytes((0x08, None), &[553, 552]),
        Some(vec![0x00, 0x00, 0xFA, 0x87])
    );
    // a later push with only the low word still yields the full value
    assert!(cache.update((0x08, None), 552, Some(0xFA88)));
    assert_eq!(
        cache.bytes((0x08, None), &[553, 552]),
        Some(vec![0x00, 0x00, 0xFA, 0x88])
    );
}

#[test]
fn reports_whether_a_word_changed() {
    let mut cache = TelegramCache::default();
    assert!(cache.update((0x08, None), 5, Some(1)));
    assert!(!cache.update((0x08, None), 5, Some(1)));
    assert!(cache.update((0x08, None), 5, None), "value disappeared");
    assert!(!cache.update((0x08, None), 5, None));
    assert_eq!(cache.bytes((0x08, None), &[5]), None);
}

#[test]
fn keys_include_the_bus_address() {
    let mut cache = TelegramCache::default();
    cache.update((0x51, None), 2593, Some(8));
    cache.update((0x52, None), 2593, Some(1));
    assert_eq!(cache.bytes((0x51, None), &[2593]), Some(vec![0, 8]));
    assert_eq!(cache.bytes((0x52, None), &[2593]), Some(vec![0, 1]));
    assert_eq!(cache.bytes((0x53, None), &[2593]), None);
}

#[test]
fn forgets_everything_on_clear() {
    let mut cache = TelegramCache::default();
    cache.update((0x08, None), 5, Some(1));
    cache.clear();
    assert_eq!(cache.bytes((0x08, None), &[5]), None);
}

#[test]
fn keys_include_the_service_number() {
    let mut cache = TelegramCache::default();
    cache.update((0x08, None), 5, Some(1));
    cache.update((0x08, Some(5023)), 5, Some(2));
    assert_eq!(cache.bytes((0x08, None), &[5]), Some(vec![0, 1]));
    assert_eq!(cache.bytes((0x08, Some(5023)), &[5]), Some(vec![0, 2]));
}
