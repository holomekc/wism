//! Heap use of the built-in catalog and of a detection, measured with a counting allocator:
//! `cargo run --release -p wism-bridge --example catalog_memory [language]`.
//!
//! Detects the reference installation of the research notes (CGB-2, BM-2, mixer module) from
//! the gateway fixture the detection tests use.

#![allow(unsafe_code, reason = "a counting global allocator")]
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    reason = "a measurement tool"
)]

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Instant;

use wism_bridge::connect::{PlanOptions, plan_detected};
use wism_bridge::detection::{detect, system_config};
use wism_bridge::serve::{Gateway, GatewayError};
use wism_gateway::session::Event;
use wism_model::catalog::{Catalog, CatalogData, Languages};
use wism_proto::bundle::{EntryKind, EntryState, RequestEntry, ResponseEntry};
use wism_proto::logon::{LogonResponse, LogonState};
use wism_proto::system_config as proto;

struct Counting;

static CURRENT: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

fn grew(size: usize) {
    let now = CURRENT.fetch_add(size, Ordering::Relaxed) + size;
    PEAK.fetch_max(now, Ordering::Relaxed);
}

// SAFETY: forwards to the system allocator and only counts.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        // SAFETY: same contract as the caller's.
        let p = unsafe { System.alloc(layout) };
        if !p.is_null() {
            grew(layout.size());
        }
        p
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: same contract as the caller's.
        unsafe { System.dealloc(ptr, layout) };
        CURRENT.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // SAFETY: same contract as the caller's.
        let p = unsafe { System.realloc(ptr, layout, new_size) };
        if !p.is_null() {
            CURRENT.fetch_sub(layout.size(), Ordering::Relaxed);
            grew(new_size);
        }
        p
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

fn mib(bytes: usize) -> String {
    format!("{:6.2} MiB", bytes as f64 / 1_048_576.0)
}

fn rss() -> String {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|s| {
            s.lines()
                .find(|l| l.starts_with("VmRSS:"))
                .map(|l| l.trim_start_matches("VmRSS:").trim().to_owned())
        })
        .unwrap_or_default()
}

/// Prints the heap in use and the peak since the last report.
fn report(stage: &str) {
    let current = CURRENT.load(Ordering::Relaxed);
    let peak = PEAK.swap(current, Ordering::Relaxed);
    println!(
        "{stage:<44} heap {}  peak {}  rss {}",
        mib(current),
        mib(peak),
        rss()
    );
}

/// Heap freed by dropping `value`.
fn size_of_drop<T>(value: T) -> usize {
    let before = CURRENT.load(Ordering::Relaxed);
    drop(value);
    before - CURRENT.load(Ordering::Relaxed)
}

fn main() {
    let language = std::env::args().nth(1).unwrap_or_else(|| "en".to_owned());
    println!(
        "embedded catalog (compressed, not heap):    {}",
        mib(wism_data::CATALOG_DEFLATE.len())
    );
    report("start");

    breakdown(&language);
    report("after the breakdown");

    let started = Instant::now();
    let all = wism_data::catalog().unwrap();
    report(&format!("all languages loaded ({:.0?})", started.elapsed()));
    drop(all);
    report("all languages dropped");

    let started = Instant::now();
    let catalog = wism_data::catalog_with(Languages::Preferred(&[&language])).unwrap();
    report(&format!("{language} loaded ({:.0?})", started.elapsed()));

    let runtime = tokio::runtime::Builder::new_current_thread()
        .build()
        .unwrap();
    let detected = runtime
        .block_on(detect(
            &mut reference_gateway(),
            &reference_config(),
            &catalog,
        ))
        .unwrap();
    report("detected");
    let logon = LogonResponse {
        state: LogonState::Ok,
        error_message: None,
        installation_name: None,
        serial_number: None,
        software_version: Some("4.50".into()),
        hardware_version: None,
        gateway_type: Some("Link".into()),
    };
    let options = PlanOptions {
        language: &language,
        unique_id_prefix: "wism_ism7",
        expert: true,
    };
    let served = plan_detected(&catalog, &logon, &detected, &options);
    report("planned");
    println!(
        "  served: {} devices, {} values",
        served.devices.len(),
        served.points.len()
    );
    let detected_size = size_of_drop(detected);
    report("detection result dropped");
    let catalog_size = size_of_drop(catalog);
    report("catalog dropped (only the plan left)");
    println!(
        "  detection result {}, catalog {}",
        mib(detected_size),
        mib(catalog_size)
    );
    drop(served);
    report("plan dropped");
}

/// What the steps of loading take, and the parts of the parsed catalog.
fn breakdown(language: &str) {
    let json = wism_data::catalog_json().unwrap();
    report("inflated JSON");
    let data: CatalogData = serde_json::from_str(&json).unwrap();
    report("parsed (JSON still held)");
    drop(json);
    report("JSON dropped");
    let mut without_texts = data.clone();
    without_texts.texts.clear();
    let copied = size_of_drop(without_texts.clone());
    let indexed = size_of_drop(Catalog::new(without_texts).unwrap()) - copied;

    let mut parts = data;
    let only_language: usize = {
        let before = CURRENT.load(Ordering::Relaxed);
        let one: HashMap<String, String> = parts
            .texts
            .iter()
            .filter_map(|(german, t)| Some((german.clone(), t.get(language)?.clone())))
            .collect();
        let size = CURRENT.load(Ordering::Relaxed) - before;
        drop(one);
        size
    };
    let rows = [
        (
            "texts (all languages)",
            size_of_drop(std::mem::take(&mut parts.texts)),
        ),
        (
            "parameters",
            size_of_drop(std::mem::take(&mut parts.parameters)),
        ),
        (
            "converters",
            size_of_drop(std::mem::take(&mut parts.converters)),
        ),
        ("views", size_of_drop(std::mem::take(&mut parts.views))),
        ("devices", size_of_drop(std::mem::take(&mut parts.devices))),
        (
            "conditions (source)",
            size_of_drop(std::mem::take(&mut parts.conditions)),
        ),
        ("faults", size_of_drop(std::mem::take(&mut parts.faults))),
    ];
    let total: usize = rows.iter().map(|(_, size)| size).sum();
    println!("  parsed catalog data {}:", mib(total));
    for (part, size) in rows {
        println!("    {part:<26} {}", mib(size));
    }
    println!(
        "    texts of {language:<17} {}  (German → {language} map alone)",
        mib(only_language)
    );
    println!(
        "  Catalog::new adds (indexes, compiled conditions): {}",
        mib(indexed)
    );
}

fn reference_config() -> wism_model::detect::SystemConfig {
    system_config(
        &proto::parse_response(include_str!(
            "../../wism-proto/tests/fixtures/systemconfig-response.xml"
        ))
        .unwrap(),
        Some("4.50"),
    )
}

/// The answers of the reference installation (see `tests/detection.rs`); other reads are
/// refused.
fn reference_gateway() -> FakeGateway {
    FakeGateway(HashMap::from([
        ((0x08, 10033), 1),
        ((0x08, 10075), 3),
        ((0x08, 2751), 0),
        ((0x08, 10804), 0),
        ((0x08, 10805), 0),
        ((0x51, 2593), 8),
        ((0x35, 10185), 330),
        ((0x35, 10165), 0),
        ((0x35, 10163), 258),
        ((0x35, 10162), 0),
        ((0x35, 10920), 0),
        ((0x35, 10812), 0),
        ((0x35, 10130), 1),
    ]))
}

struct FakeGateway(HashMap<(u8, u16), u16>);

impl Gateway for FakeGateway {
    async fn pull(
        &mut self,
        entries: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, GatewayError> {
        Ok(entries
            .iter()
            .flat_map(|e| match e {
                RequestEntry::Read {
                    bus_address,
                    infonumbers,
                    service,
                    ..
                } => infonumbers
                    .iter()
                    .map(|&n| {
                        let value = self.0.get(&(*bus_address, n)).copied();
                        ResponseEntry {
                            kind: EntryKind::Read,
                            seq: "A;0".into(),
                            bus_address: *bus_address,
                            infonumber: n,
                            value,
                            state: if value.is_some() {
                                EntryState::Ok
                            } else {
                                EntryState::Error
                            },
                            service: *service,
                        }
                    })
                    .collect::<Vec<_>>(),
                RequestEntry::Write { .. } => vec![],
            })
            .collect())
    }

    async fn subscribe(
        &mut self,
        _: Vec<RequestEntry>,
    ) -> Result<Vec<ResponseEntry>, GatewayError> {
        Ok(vec![])
    }

    async fn write(&mut self, _: Vec<RequestEntry>) -> Result<Vec<ResponseEntry>, GatewayError> {
        Ok(vec![])
    }

    async fn next_event(&mut self) -> Option<Event> {
        None
    }

    async fn close(self) {}
}
