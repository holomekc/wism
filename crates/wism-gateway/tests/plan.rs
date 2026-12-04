//! Turning the values to read into gateway requests.

#![allow(clippy::panic)]

use wism_gateway::plan::{ReadItem, read_entries, sampled_entries};
use wism_proto::bundle::RequestEntry;

fn item(ba: u8, telegrams: &[u16], service: Option<u16>) -> ReadItem {
    ReadItem {
        bus_address: ba,
        telegrams: telegrams.to_vec(),
        service,
    }
}

fn ins(entries: &[RequestEntry]) -> Vec<(u8, Vec<u16>, Option<u16>)> {
    entries
        .iter()
        .map(|e| match e {
            RequestEntry::Read {
                bus_address,
                infonumbers,
                service,
                ..
            } => (*bus_address, infonumbers.clone(), *service),
            RequestEntry::Write { .. } => panic!("write"),
        })
        .collect()
}

#[test]
fn one_entry_per_telegram_as_the_official_client_sends_them() {
    // Several info numbers in one `ird` would be the eBus five-info-number service, which
    // the official client does not use over LAN.
    let e = read_entries(
        &[
            item(0x08, &[553, 552], None),
            item(0x35, &[10185], Some(5023)),
        ],
        Some(60),
    );
    assert_eq!(
        ins(&e),
        vec![
            (0x08, vec![552], None),
            (0x08, vec![553], None),
            (0x35, vec![10185], Some(5023))
        ]
    );
    let seqs: Vec<&str> = e
        .iter()
        .map(|e| match e {
            RequestEntry::Read { seq, .. } => seq.as_str(),
            RequestEntry::Write { .. } => panic!("write"),
        })
        .collect();
    // the parts of one value share a sequence that lists them, sorted
    assert_eq!(seqs, ["C;0;552;553", "C;0;552;553", "A;1"]);
    assert!(matches!(
        &e[0],
        RequestEntry::Read {
            sampling_secs: Some(60),
            ..
        }
    ));
}

#[test]
fn reads_every_telegram_only_once() {
    // Variants of a parameter and parameters sharing a telegram are read once.
    let e = read_entries(
        &[
            item(0x51, &[273], None),
            item(0x51, &[273], None),
            item(0x08, &[553, 552], None),
            item(0x08, &[552], None),
        ],
        None,
    );
    assert_eq!(
        ins(&e),
        vec![
            (0x51, vec![273], None),
            (0x08, vec![552], None),
            (0x08, vec![553], None)
        ]
    );
}

#[test]
fn the_same_telegram_through_another_service_is_a_different_read() {
    let e = read_entries(&[item(0x08, &[5], None), item(0x08, &[5], Some(1))], None);
    assert_eq!(ins(&e).len(), 2);
}

#[test]
fn values_without_telegrams_are_skipped() {
    assert!(read_entries(&[item(0x08, &[], None)], None).is_empty());
}

#[test]
fn sequence_ids_are_unique() {
    let e = read_entries(&[item(0x08, &[1], None), item(0x08, &[2], None)], None);
    let seqs: Vec<_> = e
        .iter()
        .map(|e| match e {
            RequestEntry::Read { seq, .. } => seq.clone(),
            RequestEntry::Write { .. } => unreachable!(),
        })
        .collect();
    assert_eq!(seqs, vec!["A;0", "A;1"]);
}

#[test]
fn several_sampling_classes_share_numbering_and_reads() {
    let fast = [item(0x08, &[1], None), item(0x08, &[3, 2], None)];
    let slow = [item(0x08, &[2], None), item(0x08, &[4], None)];
    let e = sampled_entries(&[(&fast, 60), (&slow, 300)]);
    let got: Vec<(Vec<u16>, &str, Option<u16>)> = e
        .iter()
        .map(|e| match e {
            RequestEntry::Read {
                infonumbers,
                seq,
                sampling_secs,
                ..
            } => (infonumbers.clone(), seq.as_str(), *sampling_secs),
            RequestEntry::Write { .. } => panic!("write"),
        })
        .collect();
    // telegram 2 is read once, in the first class that has it
    assert_eq!(
        got,
        [
            (vec![1], "A;0", Some(60)),
            (vec![2], "C;1;2;3", Some(60)),
            (vec![3], "C;1;2;3", Some(60)),
            (vec![4], "A;2", Some(300)),
        ]
    );
}
