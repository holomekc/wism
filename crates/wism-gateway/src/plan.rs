//! What to read from the gateway.

use std::collections::HashSet;

use wism_proto::bundle::RequestEntry;

/// One value: the telegrams its converter needs, in converter order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadItem {
    pub bus_address: u8,
    pub telegrams: Vec<u16>,
    pub service: Option<u16>,
}

/// Read entries for the items: one per item with all telegrams not read yet. Telegrams that
/// several items share (variants of a parameter, or values built from overlapping telegrams)
/// are read once; the telegram cache serves all of them.
pub fn read_entries(items: &[ReadItem], sampling_secs: Option<u16>) -> Vec<RequestEntry> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for item in items {
        let infonumbers: Vec<u16> = item
            .telegrams
            .iter()
            .copied()
            .filter(|&t| seen.insert((item.bus_address, t, item.service)))
            .collect();
        if infonumbers.is_empty() {
            continue;
        }
        out.push(RequestEntry::Read {
            seq: format!("A;{}", out.len()),
            bus_address: item.bus_address,
            infonumbers,
            sampling_secs,
            service: item.service,
        });
    }
    out
}
