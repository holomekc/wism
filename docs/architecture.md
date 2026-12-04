# Architecture

wism connects a WOLF ISM7 gateway to MQTT (and Home Assistant). The code is a Cargo
workspace organised as ports and adapters: pure crates hold the domain knowledge and are
tested without network; thin adapter crates do I/O.

```
        ┌──────────────┐                         ┌──────────────┐
        │     wism     │ binary: config, wiring, │   wism-py    │ Python bindings for
        │              │ signals                 │              │ the HA integration
        └──────┬───────┘                         └──────┬───────┘
               │        ┌─────────────┐                 │
               ├───────▶│  wism-mqtt  │ topics, HA      │
               │        │             │ discovery, sink │
               │        └──────┬──────┘                 │
               ▼               ▼                        ▼
        ┌──────────────────────────────────────────────────────┐
        │                      wism-bridge                      │
        │ entities, typed states, session engine (Sink, Input), │
        │ supervision, per-host guard, connect + detection      │
        └──────┬───────────────────────────┬───────────────────┘
               ▼                           ▼
        ┌─────────────┐            ┌───────────────┐      ┌───────────────┐
        │wism-gateway │            │  wism-model   │◀─────│ wism-analysis │
        │ ISM7 I/O,   │            │ WOLF data,    │      │ heating check │
        │ TLS, session│            │ conversion,   │      │ (pure rules)  │
        └──────┬──────┘            │ detection     │      └───────────────┘
               ▼                   └───────────────┘
        ┌─────────────┐
        │ wism-proto  │ frames, XML messages
        └─────────────┘
```

## Crates

| Crate | Responsibility | I/O |
|---|---|---|
| `wism-proto` | frame codec, message types, request/response XML | none |
| `wism-model` | WOLF data set (generated from the official app), device templates, parameters, value conversion raw ↔ value, device detection, parameter availability | none |
| `wism-data` (in `data/`) | the WOLF catalog, the client certificate and the gateway root CA, built in (see [data.md](data.md)) | none |
| `wism-gateway` | TLS connection, login, keep-alive, clean shutdown, request correlation, read scheduling (chunked subscriptions and reads), reconnect backoff | network |
| `wism-analysis` | KPIs and heating-check rules over time series | none |
| `wism-bridge` | application layer, independent of MQTT: entity vocabulary (`entities`), typed states (`values`), write validation (`command`), the session engine (`serve`), supervision (`supervise`), one connection per gateway (`guard`), connecting and detection (`connect`, `detection`, `plan`) | through the traits below |
| `wism-mqtt` | topic schema, Home Assistant discovery JSON, the inventory of announced entities (removal of vanished ones), the MQTT `Sink`, the MQTT client | network |
| `wism-py` | Python bindings (PyO3) for the native Home Assistant integration, see [ha-integration.md](ha-integration.md) | via the crates it wraps |
| `wism` | configuration, wiring, health endpoint, graceful shutdown | process |

## TLS

The gateways speak TLS 1.2 with static RSA only (`AES256-SHA256`) and require the client
certificate, so `wism_gateway::tls` uses OpenSSL at security level 0. It verifies the gateway
certificate as the WOLF client does:

- the chain leads to the built-in root `LuCon Root CA (direct)`, the only trusted one;
- the name is `ism7.server`, whatever host or address is configured (also sent as SNI);
- it is valid now; revocation is not checked.

A failure is `TlsError::Untrusted` ("gateway certificate not trusted: hostname mismatch", or
"… not yet valid" after booting with a wrong clock) and is retried with the reconnect backoff.
`WISM_GATEWAY_ROOT` replaces the root, `WISM_GATEWAY_VERIFY=false` (Python:
`verify_certificate=False`) turns verification off.

## Serving a gateway

`wism_bridge::serve::serve` is the session engine. It subscribes every value (which reads the
first values), validates and writes, and reports what happens as neutral `SessionEvent`s to a
`Sink`:

- `Announce(Arc<Served>)` (devices and entities, and the gaps of an incomplete detection),
  then `Online`;
- `Changed(Vec<Change>)` with typed `State`s (`Number(Decimal)`, `Bool`, `Key(i64)`, `Text`);
- `Ready` once the first values are read and subscribed (once per session);
- `Refused(Refused)` for writes that were not done or not accepted;
- `Offline` once the gateway connection is closed.

Its inputs are `Input::Command(Command)` (with an optional oneshot reply that receives the
value read back or a `WriteError`) and `Input::Resync` (announce everything again).
`supervise` reconnects with backoff and refuses commands while no session runs. It holds a
`HostLease` from `wism_bridge::guard::HostGuard`, so only one connection per gateway exists
in a process and the reconnect delay survives a restart of the supervisor.
`wism_bridge::connect` opens a session (TLS, logon, system configuration, detection; also as
separate steps: `log_on`, `LoggedOn::detect`, `plan_detected`) and builds the serving plan;
`GatewayConnector` is the `Connector` that `supervise` uses. `wism_bridge::testing` (feature
`testing`) is a scripted fake gateway that speaks the wire protocol in memory.

The MQTT bridge plugs in `wism_mqtt::sink::MqttSink` (topics, discovery, `bridge/state`,
`bridge/error`), and the MQTT client delivers `Input`s. The Python bindings plug in their own
sink and command channel; both share the engine, its safety rules and its tests.

## Rules

- Dependencies point inwards: adapters depend on pure crates and on the application layer,
  never the other way. `wism-bridge` does not know MQTT; `wism-mqtt` depends on it.
- Boundaries are traits (`Gateway`, `Sink`, `Connector`, MQTT's `Publisher`), so the
  application layer is tested with fakes.
- WOLF knowledge comes from data generated out of the official app, not from hand-written
  tables in code. The generator lives in `tools/`.
- TDD per feature: failing test → minimal implementation → refactor → review.
- No `unwrap` in non-test code; errors are typed (`thiserror`) in libraries.
