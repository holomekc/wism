//! Opening a gateway session: logon, system configuration and detection, against a scripted
//! fake gateway on an in-memory stream.

#![allow(clippy::expect_used, clippy::unwrap_used)]

use std::time::Duration;

use futures::{SinkExt, StreamExt};
use tokio::io::DuplexStream;
use tokio::sync::watch;
use tokio_util::codec::Framed;
use wism_bridge::connect::{
    LoggedOn, Opened, PlanOptions, log_on, open_stream, plan_detected, serving_plan,
};
use wism_bridge::serve::{DetectionGap, Gateway, ReadAddress};
use wism_bridge::supervise::ConnectError;
use wism_gateway::codec::{Frame, FrameCodec};
use wism_model::catalog::Catalog;
use wism_proto::logon::LogonState;
use wism_proto::message_type::MessageType;

const CATALOG: &str = r#"{
  "format": 1, "source": "test", "devices": [], "views": [], "conditions": {},
  "parameters": [], "converters": [], "texts": {}
}"#;

const LOGON_OK: &str = r#"<direct-logon-response state="ok"><type>Link</type><ism-softwareversion>4.50</ism-softwareversion></direct-logon-response>"#;

const NO_DEVICES: &str = r#"<read-systemconfig-response sid="1"><busconfig type="ebus"><busDevices>
   </busDevices></busconfig></read-systemconfig-response>"#;

struct FakeGateway(Framed<DuplexStream, FrameCodec>);

impl FakeGateway {
    /// The next request other than a keep-alive; `None` once the client closed.
    async fn next(&mut self) -> Option<MessageType> {
        loop {
            let frame = tokio::time::timeout(Duration::from_secs(600), self.0.next())
                .await
                .expect("the client waited too long")?
                .ok()?;
            let ty = MessageType::try_from(frame.msg_type).ok()?;
            if ty != MessageType::KeepAlive {
                return Some(ty);
            }
        }
    }

    async fn expect(&mut self, ty: MessageType) {
        assert_eq!(self.next().await, Some(ty));
    }

    async fn reply(&mut self, ty: MessageType, xml: &str) {
        self.0
            .send(Frame {
                msg_type: ty.into(),
                payload: xml.as_bytes().to_vec(),
            })
            .await
            .unwrap();
    }

    /// The client closed the connection without another request.
    async fn expect_closed(&mut self) {
        assert_eq!(self.next().await, None, "connection closed");
    }
}

fn gateway() -> (DuplexStream, FakeGateway) {
    let (client, server) = tokio::io::duplex(64 * 1024);
    (client, FakeGateway(Framed::new(server, FrameCodec)))
}

fn catalog() -> Catalog {
    Catalog::from_json(CATALOG).unwrap()
}

#[tokio::test]
#[expect(
    clippy::similar_names,
    reason = "`opened` and `served` are the two stages"
)]
async fn logs_on_reads_the_configuration_and_detects() {
    let (stream, mut gw) = gateway();
    let server = tokio::spawn(async move {
        gw.expect(MessageType::LogonRequest).await;
        gw.reply(MessageType::LogonResponse, LOGON_OK).await;
        gw.expect(MessageType::SystemConfigRequest).await;
        gw.reply(MessageType::SystemConfigResponse, NO_DEVICES)
            .await;
        gw.expect_closed().await;
    });
    let (_stop, shutdown) = watch::channel(false);
    let catalog = catalog();
    let opened: Opened = open_stream(stream, "secret", &catalog, &shutdown)
        .await
        .unwrap();
    assert_eq!(opened.logon.software_version.as_deref(), Some("4.50"));
    assert_eq!(opened.bus_type.as_deref(), Some("ebus"));
    assert_eq!(opened.installation.gateway_firmware, 450);
    // only the gateway itself
    let templates: Vec<_> = opened
        .installation
        .devices
        .iter()
        .map(|d| d.template.as_str())
        .collect();
    assert_eq!(templates, ["ISM"]);

    let served = serving_plan(&catalog, &opened, "en", "wism_ism7");
    // the gateway has no parameters to show with an empty catalog
    assert!(served.devices.is_empty());
    assert_eq!(served.info["devices"], serde_json::json!(["ISM"]));
    assert_eq!(served.info["catalog"], "test");
    assert_eq!(served.info["gateway"]["type"], "Link");
    assert_eq!(served.info["language"], "en");
    assert_eq!(served.gaps, []);
    // an incomplete detection is reported with what is served
    let mut opened = opened;
    opened.unanswered_reads = 2;
    let refused = ReadAddress {
        bus_address: 0x08,
        service: None,
        infonumber: 1,
    };
    opened.refused_reads.insert(refused);
    let served = serving_plan(&catalog, &opened, "en", "wism_ism7");
    assert_eq!(served.gaps, [DetectionGap::UnansweredReads(2)]);
    assert_eq!(served.refused_reads.iter().collect::<Vec<_>>(), [&refused]);

    opened.gateway.close().await;
    server.await.unwrap();
}

#[tokio::test]
async fn a_refused_logon_closes_the_connection() {
    let (stream, mut gw) = gateway();
    let server = tokio::spawn(async move {
        gw.expect(MessageType::LogonRequest).await;
        gw.reply(
            MessageType::LogonResponse,
            r#"<direct-logon-response state="busy"/>"#,
        )
        .await;
        gw.expect_closed().await;
    });
    let (_stop, shutdown) = watch::channel(false);
    let result = open_stream(stream, "secret", &catalog(), &shutdown).await;
    assert_eq!(
        result.err(),
        Some(ConnectError::LogonRefused(LogonState::Busy))
    );
    server.await.unwrap();
}

#[tokio::test]
async fn a_shutdown_after_logon_stops_and_closes_cleanly() {
    let (stream, mut gw) = gateway();
    let (stop, shutdown) = watch::channel(false);
    let server = tokio::spawn(async move {
        gw.expect(MessageType::LogonRequest).await;
        stop.send(true).unwrap();
        gw.reply(MessageType::LogonResponse, LOGON_OK).await;
        // no system configuration is asked for
        gw.expect_closed().await;
    });
    let result = open_stream(stream, "secret", &catalog(), &shutdown).await;
    assert!(matches!(result, Err(ConnectError::Failed(_))));
    server.await.unwrap();
}

#[tokio::test]
async fn an_unreadable_system_configuration_fails_and_closes() {
    let (stream, mut gw) = gateway();
    let server = tokio::spawn(async move {
        gw.expect(MessageType::LogonRequest).await;
        gw.reply(MessageType::LogonResponse, LOGON_OK).await;
        gw.expect(MessageType::SystemConfigRequest).await;
        gw.reply(MessageType::SystemConfigResponse, "<not xml")
            .await;
        gw.expect_closed().await;
    });
    let (_stop, shutdown) = watch::channel(false);
    let result = open_stream(stream, "secret", &catalog(), &shutdown).await;
    match result {
        Err(ConnectError::Failed(e)) => assert!(e.contains("system configuration"), "{e}"),
        other => panic!("{:?}", other.err()),
    }
    server.await.unwrap();
}

#[tokio::test]
#[expect(clippy::similar_names, reason = "`server` and `served` are unrelated")]
async fn logs_on_first_and_detects_on_request() {
    let (stream, mut gw) = gateway();
    let server = tokio::spawn(async move {
        gw.expect(MessageType::LogonRequest).await;
        gw.reply(MessageType::LogonResponse, LOGON_OK).await;
        gw.expect(MessageType::SystemConfigRequest).await;
        gw.reply(MessageType::SystemConfigResponse, NO_DEVICES)
            .await;
        gw.expect_closed().await;
    });
    let (_stop, shutdown) = watch::channel(false);
    let mut logged_on: LoggedOn = log_on(stream, "secret", &shutdown).await.unwrap();
    assert_eq!(logged_on.logon.gateway_type.as_deref(), Some("Link"));
    assert_eq!(logged_on.system.bus_type.as_deref(), Some("ebus"));

    let catalog = catalog();
    let detected = logged_on.detect(&catalog, &shutdown).await.unwrap();
    assert_eq!(detected.installation.gateway_firmware, 450);
    let options = PlanOptions {
        language: "en",
        unique_id_prefix: "wism_x",
        expert: false,
    };
    let served = plan_detected(&catalog, &logged_on.logon, &detected, &options);
    assert_eq!(served.info["devices"], serde_json::json!(["ISM"]));

    logged_on.gateway.close().await;
    server.await.unwrap();
}

#[tokio::test]
async fn a_refused_logon_on_its_own_closes_the_connection() {
    let (stream, mut gw) = gateway();
    let server = tokio::spawn(async move {
        gw.expect(MessageType::LogonRequest).await;
        gw.reply(
            MessageType::LogonResponse,
            r#"<direct-logon-response state="invalidCredentials"/>"#,
        )
        .await;
        gw.expect_closed().await;
    });
    let (_stop, shutdown) = watch::channel(false);
    let result = log_on(stream, "wrong", &shutdown).await;
    assert_eq!(
        result.err(),
        Some(ConnectError::LogonRefused(LogonState::InvalidCredentials))
    );
    server.await.unwrap();
}
