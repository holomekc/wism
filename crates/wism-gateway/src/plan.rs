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

/// Read entries for the items, one per telegram as the official client sends them: several info
/// numbers in one entry would be the eBus five-info-number service, which it does not use over
/// LAN. The parts of a multi-telegram value share a sequence `C;<value>;<in1>;<in2>…` (sorted),
/// single values get `A;<value>`. Telegrams that several items share (variants of a parameter,
/// or values built from overlapping telegrams) are read once; the telegram cache serves all of
/// them.
pub fn read_entries(items: &[ReadItem], sampling_secs: Option<u16>) -> Vec<RequestEntry> {
    entries(items.iter().map(|item| (item, sampling_secs)))
}

/// Subscription entries for several sampling classes (items, eBus sampling interval in
/// seconds), numbered and deduplicated as one [`read_entries`]: a telegram is subscribed once,
/// with the sampling of the first class that needs it.
pub fn sampled_entries(classes: &[(&[ReadItem], u16)]) -> Vec<RequestEntry> {
    entries(
        classes
            .iter()
            .flat_map(|(items, secs)| items.iter().map(move |item| (item, Some(*secs)))),
    )
}

fn entries<'a>(items: impl Iterator<Item = (&'a ReadItem, Option<u16>)>) -> Vec<RequestEntry> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut values = 0;
    for (item, sampling_secs) in items {
        let mut all = item.telegrams.clone();
        all.sort_unstable();
        all.dedup();
        let unread: Vec<u16> = all
            .iter()
            .copied()
            .filter(|&t| seen.insert((item.bus_address, t, item.service)))
            .collect();
        if unread.is_empty() {
            continue;
        }
        let seq = if all.len() > 1 {
            let parts: Vec<String> = all.iter().map(u16::to_string).collect();
            format!("C;{values};{}", parts.join(";"))
        } else {
            format!("A;{values}")
        };
        values += 1;
        out.extend(unread.into_iter().map(|infonumber| RequestEntry::Read {
            seq: seq.clone(),
            bus_address: item.bus_address,
            infonumbers: vec![infonumber],
            sampling_secs,
            service: item.service,
        }));
    }
    out
}
