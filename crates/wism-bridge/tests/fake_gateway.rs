//! The scripted fake gateway (feature `testing`) against the real stack: session, logon,
//! detection with the built-in catalog, serving, writes and a clean close.

#![allow(clippy::panic, clippy::unwrap_used)]

use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::{mpsc, watch};
use wism_bridge::connect::{PlanOptions, log_on, open_stream, plan_detected, serving_plan};
use wism_bridge::sampling::{HIGH_LOAD, Sampling, SamplingClass, bus_load};
use wism_bridge::serve::{Command, End, Gateway, Input, SessionEvent, Sink, serve};
use wism_bridge::supervise::ConnectError;
use wism_bridge::testing::{FakeGateway, Written};
use wism_bridge::translation::Registry;
use wism_gateway::plan::{ReadItem, sampled_entries};
use wism_model::catalog::Catalog;
use wism_proto::logon::LogonState;

fn catalog() -> Catalog {
    wism_data::catalog().unwrap()
}

#[derive(Clone, Default)]
struct Recorder(Arc<Mutex<Vec<SessionEvent>>>);

impl Sink for Recorder {
    async fn emit(&self, event: SessionEvent) {
        self.0.lock().unwrap().push(event);
    }
}

impl Recorder {
    fn events(&self) -> Vec<SessionEvent> {
        self.0.lock().unwrap().clone()
    }

    async fn wait_for(&self, what: impl Fn(&SessionEvent) -> bool) {
        for _ in 0..500 {
            if self.events().iter().any(&what) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        panic!("event not seen: {:?}", self.events());
    }
}

async fn until(what: impl Fn() -> bool) {
    for _ in 0..500 {
        if what() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("condition not reached");
}

#[tokio::test]
async fn the_reference_installation_is_detected() {
    let fake = FakeGateway::reference("secret");
    let (_stop, shutdown) = watch::channel(false);
    let catalog = catalog();
    let opened = open_stream(fake.connect().unwrap(), "secret", &catalog, &shutdown)
        .await
        .unwrap();
    let templates: Vec<&str> = opened
        .installation
        .devices
        .iter()
        .map(|d| d.template.as_str())
        .collect();
    assert_eq!(
        templates,
        ["CGB-2", "BM-2", "MM", "ISM", "MK_BM-2", "WWSystem_BM-2"]
    );
    assert_eq!(opened.logon.gateway_type.as_deref(), Some("ISM7"));
    assert_eq!(fake.stats().open, 1);

    opened.gateway.close().await;
    until(|| fake.stats().open == 0).await;
    let stats = fake.stats();
    assert_eq!((stats.logons, stats.clean_closes), (1, 1));
}

#[tokio::test]
async fn logon_refusals_and_wrong_passwords() {
    let fake = FakeGateway::reference("secret");
    let (_stop, shutdown) = watch::channel(false);
    let wrong = log_on(fake.connect().unwrap(), "wrong", &shutdown).await;
    assert_eq!(
        wrong.err(),
        Some(ConnectError::LogonRefused(LogonState::InvalidCredentials))
    );
    fake.refuse_logon(Some(LogonState::Busy));
    let busy = log_on(fake.connect().unwrap(), "secret", &shutdown).await;
    assert_eq!(
        busy.err(),
        Some(ConnectError::LogonRefused(LogonState::Busy))
    );
    fake.set_unreachable(true);
    assert!(fake.connect().is_err());
}

#[tokio::test]
#[expect(clippy::similar_names, reason = "`state` and `stats` of the fake")]
async fn serves_pushes_and_writes_then_removes_the_subscriptions() {
    let fake = FakeGateway::reference("secret");
    let (stop, mut shutdown) = watch::channel(false);
    let catalog = catalog();
    let opened = open_stream(fake.connect().unwrap(), "secret", &catalog, &shutdown)
        .await
        .unwrap();
    let served = serving_plan(&catalog, &opened, "en", "wism_test");
    let pushed = served
        .points
        .iter()
        .find(|p| {
            p.sampling == SamplingClass::Measured
                && p.telegrams.len() == 1
                && p.kind == wism_bridge::values::StateKind::Number
        })
        .expect("a pushed number")
        .clone();
    let ((device, key), target) = served
        .targets
        .iter()
        .find(|(_, t)| {
            t.telegrams.len() == 1 && matches!(t.rule, wism_bridge::command::Rule::OnOff)
        })
        .map(|(k, t)| (k.clone(), t.clone()))
        .expect("a writable switch");
    let setting = served
        .points
        .iter()
        .find(|p| p.device == device && p.key == key)
        .map(|p| (p.source.0, p.telegrams[0]))
        .unwrap();

    let sink = Recorder::default();
    let (inputs, mut inputs_rx) = mpsc::channel(4);
    let recorder = sink.clone();
    let task = tokio::spawn(async move {
        serve(
            opened.gateway,
            served,
            &recorder,
            &mut inputs_rx,
            &mut shutdown,
            &Sampling::default(),
        )
        .await
    });
    sink.wait_for(|e| *e == SessionEvent::Ready).await;
    assert!(fake.stats().subscriptions > 0);
    assert!(
        fake.subscribed()
            .contains(&(pushed.source.0, pushed.telegrams[0]))
    );
    // measured every minute, settings every five minutes
    let sampling = fake.sampling();
    assert_eq!(
        sampling.get(&(pushed.source.0, pushed.telegrams[0])),
        Some(&60)
    );
    assert_eq!(sampling.get(&setting), Some(&300));

    fake.set_value(pushed.source.0, pushed.telegrams[0], Some(42));
    sink.wait_for(|e| {
        matches!(e, SessionEvent::Changed(c) if c.iter().any(|c| c.device == pushed.device && c.key == pushed.key))
    })
    .await;

    let (command, reply) = Command::with_reply(device, key, "on");
    inputs.send(Input::Command(command)).await.unwrap();
    let state = reply.await.unwrap().unwrap();
    assert_eq!(state, Some(wism_bridge::values::State::Bool(true)));
    assert_eq!(
        fake.writes(),
        [Written {
            bus_address: target.bus_address,
            infonumber: target.telegrams[0],
            value: 1,
            service: target.service,
        }]
    );

    stop.send(true).unwrap();
    assert_eq!(task.await.unwrap(), End::Shutdown);
    until(|| fake.stats().open == 0).await;
    let stats = fake.stats();
    assert_eq!((stats.subscriptions, stats.clean_closes), (0, 1));
}

#[tokio::test]
async fn a_disconnect_ends_the_session_and_a_paused_gateway_answers_later() {
    let fake = FakeGateway::reference("secret");
    let (_stop, shutdown) = watch::channel(false);
    fake.pause(true);
    let pending = tokio::spawn({
        let stream = fake.connect().unwrap();
        let shutdown = shutdown.clone();
        async move { log_on(stream, "secret", &shutdown).await }
    });
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!pending.is_finished(), "a paused gateway does not answer");
    fake.pause(false);
    let logged_on = pending.await.unwrap().unwrap();

    let mut closed = logged_on.gateway.closed.clone();
    fake.disconnect();
    tokio::time::timeout(Duration::from_secs(5), closed.wait_for(Option::is_some))
        .await
        .expect("the client sees the connection end")
        .unwrap();
    until(|| fake.stats().open == 0).await;
    assert_eq!(fake.stats().clean_closes, 0);
}

#[tokio::test]
async fn installer_parameters_are_served_only_on_request() {
    let fake = FakeGateway::reference("secret");
    let (_stop, shutdown) = watch::channel(false);
    let catalog = catalog();
    let mut logged_on = log_on(fake.connect().unwrap(), "secret", &shutdown)
        .await
        .unwrap();
    let detected = logged_on.detect(&catalog, &shutdown).await.unwrap();
    let plan = |expert| {
        let options = PlanOptions {
            language: "en",
            unique_id_prefix: "wism_test",
            expert,
        };
        plan_detected(&catalog, &logged_on.logon, &detected, &options)
    };
    let (all, user) = (plan(true), plan(false));
    let entities = |served: &wism_bridge::serve::Served| {
        served
            .devices
            .iter()
            .flat_map(|d| d.entities.iter().map(|e| e.enabled_by_default))
            .collect::<Vec<_>>()
    };
    assert!(entities(&user).iter().all(|enabled| *enabled));
    assert!(entities(&all).len() > entities(&user).len());
    assert!(entities(&all).contains(&false));
    // device names do not depend on it
    let names = |served: &wism_bridge::serve::Served| {
        served
            .devices
            .iter()
            .map(|d| (d.device.slug.clone(), d.device.name.clone()))
            .collect::<Vec<_>>()
    };
    let user_names = names(&user);
    assert_eq!(
        names(&all)
            .iter()
            .filter(|n| user_names.contains(n))
            .count(),
        user_names.len()
    );
    logged_on.gateway.close().await;
}

#[tokio::test]
async fn the_hardware_id_is_the_serial_number_else_the_lan_mac_address() {
    let fake = FakeGateway::reference("secret");
    let (_stop, shutdown) = watch::channel(false);
    let cases = [
        (
            Some("fake-0001"),
            Some("02:00:00:00:00:01"),
            Some("FAKE0001"),
        ),
        (None, Some("02:00:00:00:00:01"), Some("020000000001")),
        (Some(" "), Some("02-00-00-00-00-01"), Some("020000000001")),
        (None, None, None),
    ];
    for (serial, mac, expected) in cases {
        let mut identity = fake.identity();
        identity.serial_number = serial.map(str::to_owned);
        identity.mac_address = mac.map(str::to_owned);
        fake.set_identity(identity);
        let logged_on = log_on(fake.connect().unwrap(), "secret", &shutdown)
            .await
            .unwrap();
        let id = logged_on.hardware_id().await.unwrap();
        assert_eq!(id.as_deref(), expected, "serial {serial:?}, MAC {mac:?}");
        logged_on.gateway.close().await;
    }
}

/// The fast class of the reference installation: the values in the plant schematics, the
/// time series of the heating check, and what the official client records in its history
/// for users, without set points, averaged values and pressure. On a reference installation
/// these were the values that changed most often:
/// boiler, return, DHW, mixer flow and outside temperatures, modulation, flue gas, pump speed,
/// burner status and operating state.
#[tokio::test]
async fn the_reference_installation_samples_its_live_values_fast() {
    let fake = FakeGateway::reference("secret");
    let (_stop, shutdown) = watch::channel(false);
    let catalog = catalog();
    let opened = open_stream(fake.connect().unwrap(), "secret", &catalog, &shutdown)
        .await
        .unwrap();
    let served = serving_plan(&catalog, &opened, "en", "wism_test");
    opened.gateway.close().await;

    let fast: Vec<String> = served
        .points
        .iter()
        .filter(|p| p.sampling == SamplingClass::Fast)
        .map(|p| format!("{}/{}", p.device, p.key))
        .collect();
    assert_eq!(
        fast,
        [
            "cgb_2_1/180142",   // operating mode
            "cgb_2_1/180143",   // burner status
            "cgb_2_1/180005",   // boiler (flow) temperature
            "cgb_2_1/180016",   // burner on/off
            "cgb_2_1/180012",   // modulation
            "cgb_2_1/180110",   // pump speed
            "cgb_2_1/180028",   // DHW charging pump
            "cgb_2_1/180026",   // 3-way valve
            "cgb_2_1/180145",   // outside temperature
            "cgb_2_1/180008",   // return temperature
            "cgb_2_1/180006",   // DHW temperature
            "cgb_2_1/180050",   // DHW outlet temperature
            "cgb_2_1/180010",   // DHW flow rate
            "cgb_2_1/180025",   // heating circuit pump
            "cgb_2_1/180054",   // flue gas temperature
            "mm_1/40001",       // mixer circuit pump output
            "mm_1/40002",       // mixer motor
            "mm_1/40027",       // mixer flow temperature (sensor)
            "mk_bm_2_1/360000", // room temperature
            "mk_bm_2_1/360011", // mixer circuit flow temperature
        ]
    );
    assert_eq!(served.counts(), [20, 34, 90]);
    // entities carry the class too
    let entity = served
        .devices
        .iter()
        .flat_map(|d| d.entities.iter().map(move |e| (d.device.slug.as_str(), e)))
        .find(|(d, e)| *d == "cgb_2_1" && e.key == "180005")
        .unwrap()
        .1;
    assert_eq!(entity.sampling, SamplingClass::Fast);
    // every writable value is slow
    assert!(served.points.iter().all(|p| {
        !served
            .targets
            .contains_key(&(p.device.clone(), p.key.clone()))
            || p.sampling == SamplingClass::Slow
    }));

    // 10/30/300 s stays well below what the eBus manages
    let sampling = Sampling {
        fast_secs: 10,
        measured_secs: 30,
        ..Sampling::default()
    };
    let reads = SamplingClass::ALL.map(|c| (served.reads(c), sampling.secs(c)));
    let classes: Vec<(&[ReadItem], u16)> = reads.iter().map(|(r, s)| (r.as_slice(), *s)).collect();
    let load = bus_load(&sampled_entries(&classes));
    assert!(load < HIGH_LOAD, "{load}");
}

/// Every device and entity of the reference installation has a translation key in the
/// built-in registry, so Home Assistant names them in its language.
#[tokio::test]
async fn the_reference_installation_is_named_by_translation_keys() {
    let fake = FakeGateway::reference("secret");
    let (_stop, shutdown) = watch::channel(false);
    let catalog = catalog();
    let registry = Registry::from_json(wism_data::TRANSLATION_KEYS).unwrap();
    let opened = open_stream(fake.connect().unwrap(), "secret", &catalog, &shutdown)
        .await
        .unwrap();
    let served = serving_plan(&catalog, &opened, "de", "wism_test");
    assert!(!served.devices.is_empty());
    for d in &served.devices {
        let device = registry.device_name(&d.device.german_name, d.device.name_index);
        assert!(device.key.is_some(), "{:?}", d.device);
        for e in &d.entities {
            let p = catalog.parameter(e.key.parse().unwrap()).unwrap();
            let name = registry.entity_name(p, e.category.is_some());
            assert!(name.key.is_some(), "{} {}", d.device.slug, p.name);
        }
    }
}
