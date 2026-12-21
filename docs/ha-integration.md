# Native Home Assistant integration (design record)

Status: **accepted** (decisions below, 2026-12-03), with the Python API implemented in `crates/wism-py`.
The catalog and the client certificate ship with wism; Python wheels are built on release and
published on PyPI. The integration installs through HACS as a custom repository.

## Context

wism bridges WOLF ISM7 / WOLF Link gateways to MQTT with Home Assistant discovery. The next
step is a native Home Assistant integration: installed through HACS, set up in the UI (config
flow), no MQTT broker needed.

Constraints:

- **One codebase** for the protocol, device detection, value conversion and write validation.
  These are the parts that took the research in `docs/research/` and that can harm a heating
  system or lock a gateway when they are wrong. A second implementation would drift.
- Home Assistant OS and the container image run **Alpine (musl)**. Home Assistant 2026.12 ships
  Python 3.14.10 on Alpine 3.24 (checked in `ghcr.io/home-assistant/home-assistant:stable`).
  Home Assistant Core installs (venv) run on glibc. 32-bit systems (armv7, i386) are no longer
  supported by Home Assistant.
- The gateways need TLS 1.2 with static RSA (`AES256-SHA256`, `@SECLEVEL=0`; WOLF Link
  firmware 5.20 switched to ECDHE) and a PKCS#12
  client certificate that only OpenSSL's legacy provider can decrypt (RC2-40).
- The WOLF catalog and the client certificate belong to WOLF. Both ship with wism because
  they are already public (see [Catalog distribution](#catalog-distribution)).

## Decision 1: Rust core with Python bindings (PyO3), not a Python port

| | PyO3 core (proposed) | Pure-Python port |
|---|---|---|
| One codebase | yes: the integration calls the same Rust code as the MQTT bridge | no: detection (topology, preload, selection), the condition language, 15 converters and write validation would be written twice |
| Gateway safety (one request in flight, keep-alive, clean close, backoff) | reused, already tested with fakes | re-implemented, re-tested |
| TLS | OpenSSL vendored into the wheel: static RSA and the legacy provider work regardless of the host (proven, see below) | Python `ssl` can do `AES256-SHA256:@SECLEVEL=0`, but cannot read PKCS#12; needs `cryptography` (a Home Assistant dependency) to convert the RC2 certificate, which depends on that build's legacy provider |
| Distribution | wheels per platform; a build matrix in CI | pure Python wheel, trivial |
| Home Assistant core acceptance | allowed: core requires a separate PyPI library, and binary wheels are common (`orjson`, `pydantic-core`, `cryptography`); musllinux wheels must exist or Home Assistant's wheel builder must be able to build from sdist (needs Rust) | easier to review for Python-only reviewers |
| Contributors | Rust for logic, Python only for Home Assistant glue | Python only |
| Debugging | two languages; Rust panics must never cross into Python (no `unwrap` rule already holds) | one language |

**Decision:** PyO3 core. The integration stays a thin layer of Home Assistant glue; anything
WOLF-specific is decided in Rust. HACS is the target; core acceptance is not a near-term goal
(it would also need WOLF's data in a core dependency).

### Technical choices

- **PyO3 0.30 with `abi3-py313`**: one wheel per platform for every CPython ≥ 3.13
  (Home Assistant moved to 3.14 already; the same wheel works). Built with **maturin** (≥ 1.9.4,
  which sets `PYO3_BUILD_EXTENSION_MODULE`; the deprecated `extension-module` feature is not
  used).
- **Wheel matrix**: `musllinux_1_2` x86_64 + aarch64 (Home Assistant OS, Container,
  Supervised) and `manylinux_2_17` x86_64 + aarch64 (Core installs, development). Built with
  `--zig`, like the existing static binaries (`cargo-zigbuild`). armv7 builds as well but is
  not shipped, since Home Assistant dropped 32-bit. An sdist is published so other platforms
  (macOS for development) can build with a Rust toolchain. A wheel is about 3 MB.
- **OpenSSL vendored** (`openssl` with `vendored`, as the binary already does). The
  extension carries its own OpenSSL 3.6 with the legacy provider built in, independent of
  the OpenSSL that Python's `ssl` module uses. The extension exports only its `PyInit_*` entry points
  (checked with `nm -D`), so the two do not clash. The spike tests run both in one process: Python's `ssl` as the
  server, wism's OpenSSL as the client. Security updates of OpenSSL require a wism release
  (dependabot on `openssl-src`).
- **Async**: `pyo3-async-runtimes` with tokio. One tokio runtime per process, configured when
  `wism._core` is imported: two worker threads (named `wism-runtime`), because a home server
  is small and the work is I/O.
  Rust futures complete on Home Assistant's event loop through `call_soon_threadsafe`. The
  event loop is never blocked; a test proves this by running a server on the same loop while
  Rust waits.
- **Cancellation**: `future_into_py` drops the Rust future when Python cancels the await.
  Home Assistant cancels all the time: timeouts in flows, entry unloads, shutdown. Dropping a
  gateway session mid-request is exactly the unclean disconnect that can lock a gateway.
  Rule: **gateway work always runs in a spawned tokio task owned by the Rust object; Python
  only awaits a handle.** A cancelled await stops the waiting, not the session. Closing is
  explicit (`await gw.close()`) and bounded (`close(timeout=…)`). The spike follows the rule and
  tests it (`test_cancelling_does_not_drop_the_connection`).
- **Blocking work** (loading a multi-megabyte catalog) releases the GIL. Home Assistant calls
  it through `hass.async_add_executor_job`.

## Python API (implemented)

Package `wism` (import name), Rust extension `wism._core`, typed (`py.typed`, `_core.pyi`).
All errors derive from `wism.WismError`, which has `retry_after: float | None` (seconds,
wism's reconnect delay, when the error carries one). Wrong use of the API raises
`wism.UsageError` (also a `RuntimeError`), a bad argument `wism.InvalidValueError` (also a
`ValueError`). The exceptions are Python classes (`wism._errors`); Rust hands over their
arguments and Python builds the exception when it is raised, so errors made on tokio workers
need no GIL.

```python
import wism

# Catalog: blocking, run in an executor.
catalog = wism.Catalog.default(languages=["de", "en"])  # built in; or Catalog.load(path) /
                                         # from_json(text); keeps the texts of the first
                                         # language it has (all without `languages`)
catalog.source                           # "WOLF Smartset 4.0.7"
catalog.language                         # "de"
catalog.languages                        # ["cs", "de", "en", ...], also those not loaded

# Connect: lease, TCP, TLS (built-in client certificate), logon, system configuration, all
# within `timeout`. Raises
#   wism.GatewayUnreachable  TCP failed, or timed out while connecting or logging on (the
#                            timeout counts as a failed attempt; retry_after: wism's backoff),
#                            or an earlier session of this process to the same gateway was
#                            still open or closing when the timeout passed, or the host name
#                            did not resolve in time (retry_after None)
#   wism.LogonRefused        reason="invalid_credentials" | "busy" | "pending" | "error" | ...
#   wism.TlsError            certificate unreadable, wrong certificate password, handshake failed,
#                            gateway certificate not trusted (retry_after: wism's backoff)
#   wism.GatewayError        system configuration unreadable, neither serial number nor MAC
gw = await wism.Gateway.connect(host, password, port=9092, timeout=30.0)
#   cert= / cert_password= replace the built-in client certificate; verify_certificate=False
#   skips verifying the gateway certificate (see architecture.md, TLS).
gw.info.identity         # stable id: SHA-256 of the serial number (or MAC), 24 hex digits
gw.info.identities       # [identity, the other id]: serial number and MAC address, hashed
gw.info.type             # "ISM7", "Link", ...
gw.info.firmware         # "4.50"

# Detection on the session `connect` opened (no reconnect): three read phases, as the
# official client. Without `expert`, installer parameters are left out; with it they are
# config/diagnostic entities, disabled by default.
installation = await gw.detect(catalog, language="de", expert=False)
for device in installation.devices:      # Device: slug, name, model, sw_version, via,
                                         #   translation_key, translation_placeholders
    for entity in device.entities:      # Entity: key, platform, name, unit, device_class,
        ...                              #   state_class, min, max, step, options {key: text}
                                         #   (display order), entity_category,
                                         #   enabled_by_default, display_precision,
                                         #   sampling ("fast" | "measured" | "slow"),
                                         #   translation_key, translation_placeholders,
                                         #   state_keys {key: state key} (option lists)

# Serving: the session runs in Rust; start returns once serving has begun.
# Sampling intervals in seconds (at least 10, else InvalidValueError); overrides map
# "device/key" to a class, unknown keys are logged and ignored.
await gw.start(installation, fast_sampling=60, measured_sampling=60, slow_sampling=300,
               overrides={"cgb_2_1/180005": "fast"})
async for changes in gw.changes():       # list[Change(device, key, state)]
    ...                                  # state: Decimal | int (option key) | bool | str | None
gw.online                                # True from the first read until the session ends
gw.connection                            # Connection(online, reason, error, next_attempt):
                                         #   reason "unreachable" | "tls" | "logon_refused" |
                                         #   "failed" after a failed attempt, next_attempt in
                                         #   epoch seconds; a failed attempt yields a batch too
# The library's log records (tracing) go to Python logging: loggers wism_bridge.*,
# wism_gateway.*.

# Writes: validated against the WOLF data, written, read back.
state = await gw.write(device="bm_2_0", key="5112", payload="21.5")
#   wism.CommandError before anything is sent (read-only, unknown, out of range, step,
#   unknown option); wism.GatewayError if the gateway rejects it, is offline or still
#   reading the first values, or the session ends while writing.

await gw.close(timeout=10.0)   # removes subscriptions, closes TLS cleanly; idempotent
```

How it behaves:

- **One task per session.** `connect` spawns a tokio task that takes the per-host lease,
  connects and logs on, then owns the session and the lease until the session is closed.
  `detect`, `start` and `write` are requests to that task; Python only awaits answers. A
  cancelled await (or the connect timeout) stops the waiting, never the session: an
  abandoned connect stops between requests and closes cleanly, a cancelled `detect` still
  completes, and a cancelled `write` may still be carried out. A `Gateway` that is
  garbage-collected without `close` closes its session as well. The lease is released only
  after the session is closed, so a reload's `connect` waits for the previous `close`.
- **`close`** stops the session (subscriptions removed, TLS closed) and waits at most
  `timeout` seconds; if the gateway is slow the close finishes in the background, still
  holding the lease.
- **`changes()`** can be consumed once. Values are buffered from `start` on, at most one
  pending change per entity, so nothing is lost before the first iteration. The first
  batch is the first read (all served values, `None` for values the devices do not have),
  delivered with `online` turning true (`SessionEvent::Ready`); a consumer that arrives
  while the first read is still running waits for all of it. While offline, changes wait
  for the next first read (pending ones are still delivered before the iterator ends).
  Afterwards: pushes,
  write read-backs, and a batch (possibly empty) whenever `online` flips. The iterator ends
  after `close()`. It raises `LogonRefused(reason="invalid_credentials")` when a reconnect
  is refused for the password, and `GatewayError` when a different gateway (other serial
  number) answers at the address or the gateway no longer reports a serial number or MAC
  address, and `InstallationChanged` when a reconnect detected other devices or parameters
  than `detect` (a module went missing or was added): supervision gives up then; everything
  else is retried.
- **Supervision stays in Rust**: after `start`, the session opened by `connect` is handed to
  `supervise`; later sessions are opened by the task itself (same password, catalog,
  language, `expert`), with the existing backoff (30 s up to 10 min, 5 min when the gateway
  is busy). A reconnect detects again; if the devices or parameters changed, `changes()`
  raises `InstallationChanged` and the consumer detects again (the integration reloads).
- **Backoff and the guard**: failed connects (including a failed identification) are
  recorded in the process-wide guard per gateway address, and their error carries the delay
  as `retry_after` for
  `ConfigEntryNotReady(retry_after=…)`. `connect` itself does not wait out a recorded delay
  (Home Assistant's retries honour `retry_after`; a user who fixed a password must not wait
  an hour); a successful connect clears it, so serving starts at once.
  The host name is resolved once per attempt (IPv4 preferred); that address is both the
  guard's key and where the connection goes, so a name and its address share the lease.
- **Identity**: the logon answer's serial number (often the MAC address) and the LAN MAC
  address of the ISM configuration (`<ism-config-request>`; required only when there is no
  serial number). Each id is hashed: the first 96 bits of SHA-256 over `wism-gateway:` +
  the id (alphanumerics, upper case), in hex, so it is not shown in clear text; it is no
  secret, since MAC addresses are few enough to try them all. `identities` holds both
  (deduplicated: a serial number that is the MAC address gives the same id), `identity` is
  the first: the serial number's, else the MAC address's. Both are stable across addresses.
  `identity` is **not** stable across a firmware update that adds a serial number, but the
  MAC address's id stays in `identities`; consumers that store an identity match any of
  `identities` (the integration does). A gateway that reports neither is refused
  (`GatewayError`). A reconnect accepts the gateway if any id it was known by matches.
- **States are typed and ready for Home Assistant**: numbers are `decimal.Decimal`
  (exact, like the official client), on/off values `bool`, option lists the option key
  (`int`), dates/times/programs `str`, no value `None`. The mapping is in Rust
  (`State::of`).
- **Building blocks**: `Catalog.describe(ptid, writable=, expert=, language=)` →
  `Parameter` (the entity hints plus `decode(raw)`, `encode(payload)`, services and
  telegrams), `load_identity`, `default_client_cert()`, `openssl_version()` and
  `await handshake(...)`. The integration uses `detect` / `changes` / `write`, which keep bus
  addresses and service numbers inside Rust.

### Testing against a fake gateway

`wism.testing.FakeGateway` (Rust: `wism_bridge::testing`, feature `testing`) speaks the
gateway protocol in memory. It registers under a host and port, and `wism.Gateway.connect`
to that address talks to it, so the real session, detection, serving, supervision and
guard run in tests (with their own guard and `reconnect_delay`, 50 ms by default).

```python
from wism.testing import FakeGateway

fake = FakeGateway.reference(password="secret")   # CGB-2, BM-2, MM (docs/research); or
                                                  # FakeGateway(...) + add_bus_device(...)
gw = await wism.Gateway.connect(fake.host, "secret", port=fake.port)
fake.set_value(0x08, 3101, 452)      # raw telegram word; subscribers get a push
fake.subscribed()                    # [(bus_address, infonumber), ...]
fake.sampling()                      # {(bus_address, infonumber): seconds}
fake.writes()                        # [{"bus_address", "infonumber", "value", "service"}]
fake.refuse_logon("busy")            # or "invalid_credentials", ...; None to accept again
fake.set_password("new"); fake.set_unreachable(True); fake.reject_writes(True)
fake.pause(True)                     # requests are received but not answered
fake.hold_subscriptions(True)        # push subscriptions are not answered (others are)
fake.set_identity(serial_number=None, mac_address="02:00:00:00:00:09")  # from the next logon
fake.remove_bus_device(0x51)        # the next detection misses it
fake.disconnect()                    # drop every connection
fake.stats()                         # connections, open, max_open, logons, subscriptions,
                                     # clean_closes
```

`host` defaults to a unique `fake-gateway-N.invalid`; pass `host=`/`port=` to use fixed
values (a later fake replaces an earlier one at the same address). Hosts must end in
`.invalid`, so a fake can never stand in for a real gateway. `fake.close()`, or dropping
the fake, removes it from its address again (a successor at the address stays). `serial_number`,
`gateway_type` and `firmware` set what the logon reports, `mac_address` what the ISM
configuration does.

## Rust refactoring (done)

`wism-bridge` used to be tied to MQTT. Steps 1–6 are done; the MQTT bridge behaves as before,
with the existing tests as the safety net:

1. **Neutral entity vocabulary** — done. `Device`, `Entity`, `EntityKind`, `Options` and
   `Category` live in `wism_bridge::entities`; `wism-bridge` no longer depends on
   `wism-mqtt`, and `wism-mqtt` renders the vocabulary as discovery JSON. `EntityKind::Sensor`
   and `EntityKind::Number` carry the display precision (`decimals`), numbers the device
   class (exposed by wism-py as `display_precision` and `device_class`). MQTT discovery
   publishes the display precision of sensors, but no number device class: with one, Home
   Assistant converts number values to the user's unit system (70 °F is written back as
   21.11 °C) and wism refuses values off the step. **The native integration must not set a
   number device class either**, or it must round converted values to the step before writing.
2. **Typed states** — done. `ValueTracker` emits `Change { device, key, state: Option<State> }`
   with `State::{Number(Decimal), Bool(bool), Key(i64), Text(String)}`, chosen by
   `EntityKind::state_kind()`; `State::of(kind, value)` replaced the spike's `to_state`.
   `Display` renders the MQTT text (`1`/`0`, keys, normalized decimals), tested against the
   old payloads for every kind. An on/off value that is neither 0 nor 1 stays a `Number`
   (MQTT published it as the number before; Home Assistant should treat it as unknown).
3. **Sink-agnostic serving loop** — done. `wism_bridge::serve::serve` emits `SessionEvent`s
   (`Announce(Arc<Served>)`, `Online`, `Changed(Vec<Change>)`, `Ready` after the first
   reads, `Refused(Refused)`, `Offline`)
   to a `Sink` and takes `Input::Command(Command)` / `Input::Resync`. A `Command` has an
   optional oneshot reply with `Result<Option<State>, WriteError>`: the value read back, or
   `Invalid`, `NotWritable`, `Starting`, `Offline`, `Rejected` (not acknowledged) or `Failed`
   (session lost; reply only, no `Refused` event). `wism_mqtt::sink::MqttSink` renders the
   events on the existing topics; the MQTT-shaped serve tests run through it.
4. **`supervise`** — done. It takes a `Sink` and a `HostLease` from
   `wism_bridge::guard::HostGuard` (`HostGuard::global()` per process): one lease per
   `host:port` at a time, a second one waits until the first is dropped (`try_lease` does not
   wait), and the reconnect delay (`wait_time`, `record`) outlives the lease, so a reload waits
   out the rest of a backoff before its first attempt.
5. **Connector in the library** — done. `wism_bridge::connect` has `open(&GatewayConfig,
   &Catalog, &shutdown) -> Result<Opened, ConnectError>` (TLS, logon, system configuration,
   detection; closes cleanly on failure), `open_stream` for any stream (tested with a scripted
   fake gateway), `serving_plan(&Catalog, &Opened, language, unique_id_prefix)`, the
   `GatewayConnector` for `supervise` and the `SessionGateway` adapter.
6. **Unique ids** — done. `plan` takes a `unique_id_prefix` and builds
   `{prefix}_{slug}_{ptid}`; the MQTT bridge passes `wism_{bridge_id}`. The config entry's
   unique id must be stable and not private-by-design in the repo: use the gateway's identity,
   never the IP.

For the Python API (done): `SessionEvent::Ready` after the first reads, `connect::log_on` →
`LoggedOn::detect` → `plan_detected(.., PlanOptions { expert, .. })` as separate steps,
`HostLease::succeeded`, `Backoff::uniform` and the fake gateway (`wism_bridge::testing`). The
Python side adds a `Sink` that feeds `changes()`, a `Connector` that hands the session opened
by `Gateway.connect` to `supervise` before reconnecting on its own, and `Gateway.write` on top
of `Command::with_reply`.

## Home Assistant side

Domain **`wism`**. Core already has `wolflink`, which is WOLF's cloud. Manifest:
`config_flow: true`, `iot_class: local_push`, `integration_type: hub`,
`requirements: ["wism==<version>"]`, `loggers: ["wism", "wism_bridge", "wism_gateway"]`.

- **Config flow**
  Host, port (9092) and gateway password; validated by connecting with a timeout (logon
  and system configuration only). Nothing else: the catalog and the client certificate are
  built into the `wism` package. Replacing them (a newer catalog, another certificate) can be
  an advanced option later; the bridge has the same overrides.

  Then detection runs, and the flow shows what was found ("CGB-2, BM-2, 2 × MM").
  `async_set_unique_id` uses the gateway identity, and the flow aborts if the gateway is
  already configured. The flow also checks that no other client (for example the MQTT bridge)
  is connected: the gateway accepts one LAN client.
  - **Reauth** on `LogonRefused(invalid_credentials)`.
  - **Options flow**: installer parameters on/off, writes on/off (read-only mode for cautious
    users), the three sampling intervals, and a second step that moves single entities to
    another sampling class.
- **Updates**: push, not polling from Home Assistant. A plain `DataUpdateCoordinator` notifies
  every entity on every update; with several hundred entities and frequent pushes that is
  wasteful. Proposed: a small hub that consumes `gw.changes()` and calls per-entity callbacks,
  keyed by `(device, key)` (the pattern of `zwave_js` / `homekit_controller`). Availability of
  all entities follows `gw.online`.
- **Platforms**: `sensor`, `binary_sensor`, `number`, `select` and `switch` map one-to-one to
  `describe` (the table in `docs/mqtt.md`). Later:
  - `climate` per heating circuit: current temperature, set point, operating mode;
  - `water_heater` for hot water: set point and mode.

  These compose several WOLF parameters. Derive the mapping from the WOLF view templates
  (`gui.xml` groups) where possible. Where a small curated table is unavoidable, it lives in
  Rust and is documented as a deviation.
- **Devices**: the gateway is the entry's device; every WOLF device is a device with
  `via_device` = gateway, matching the MQTT bridge.
- **Connection**: the gateway device has a *Connectivity* binary sensor (diagnostic, always
  available): `off` while no session serves values, with `reason`, `error` and
  `next_attempt` from `gw.connection`. After 30 minutes offline a repair issue
  (`gateway_offline`) names the last error; it is deleted when the gateway is back.
- **Translations**: Home Assistant's own mechanism, see [Translations](#translations).
- **Diagnostics**: gateway type and firmware, catalog source, detected templates and
  parameter counts, current states, refused writes. Host, passwords, certificate and serial
  numbers are redacted (`async_redact_data`), following the no-private-data rule.
- **Repairs**: heating-check findings from `wism-analysis` become repair issues
  (`ir.async_create_issue`, not fixable, severity from the finding, evidence as
  placeholders). They are deleted when the finding goes away. wism only recommends and never
  writes. Further repair issues: a replaced catalog that fails to load, a detected device the catalog
  does not know, the gateway refusing logon because another client is connected.
- **Tests**: `pytest-homeassistant-custom-component` against a fake gateway exposed by
  wism-py (`wism.testing.FakeGateway`, backed by the fakes the Rust tests already use), so
  integration tests need no heating system.
- **Coexistence with the MQTT bridge**: one gateway has one client. A user runs either the
  bridge or the integration per gateway. Entity unique ids differ between the two, so moving
  from MQTT discovery to the integration creates new entities. Long-term statistics only
  carry over if the user renames the new entities to the old entity ids.

## Translations

Entity names, option lists and device names use Home Assistant's `translation_key`
mechanism: the frontend and the backend show them in Home Assistant's language, and entity
ids and states do not depend on it. The translation files
(`custom_components/wism/translations/<language>.json`, one per catalog language, Chinese as
`zh-Hans`; `es-419`, `pt-BR` and `zh-Hant` are copies, since Home Assistant falls back from
them to English) are generated from the catalog, which ships with wism anyway (see
[Catalog distribution](#catalog-distribution)):

```sh
cargo run -p wism-translations     # after a catalog or strings.json change; commit the result
```

CI runs it with `--check`. The generator owns the `entity` and `device` sections; the rest is
hand-written (English in `strings.json`, which is copied into `en.json`; other languages in
their file, where it is kept). It names every parameter a detected device can show, on every
platform it can be on (writable, read-only, read-only mode), and every device name detection
can give. Other languages leave out texts that read as in English; Home Assistant falls back
to English per text, so `en.json` is complete.

- **Keys** are derived once from the English text: lower case ASCII words joined by `_`
  (umlauts spelled out, accents dropped, `+` `%` `<` `>` `≤` `≥` as `plus` `percent` `lt`
  `gt` `le` `ge`, everything else separates words). A text without letters or digits in
  English falls back to the German text, then to `text`.
- **Collisions**: names and devices are assigned in sorted order of their German source; a
  key that is taken gets `_2`, `_3`, … Names, states and devices are separate namespaces.
- **State keys** only need to be unique per entity translation
  (`entity.<platform>.<key>.state`). A German state text has one base key everywhere (texts
  may share one: "Eco" and "ECO" are both `eco`). The scope of an entity translation is the
  union of the option lists of all parameters that share its key, on every platform (so a
  state keeps its key in read-only mode). Only there are colliding texts numbered (`_2`,
  `_3`, …): new texts in the order: not repeated in their list first, then the texts more
  lists of the scope have, then sorted.
- **Stability**: `data/translation-keys.json` maps each German source text to its key, and
  each scope's state texts to their keys (`state_keys`); it is only ever extended. A known text keeps its key when the English text changes; a text that
  is gone keeps its entry, so its key is never reused. Keys are part of the state of option
  lists, so changing one breaks automations: edit the registry by hand only to fix a key that
  was never released.
- **States**: option lists show state keys (`on`, `auto`, `ready_no_charge_6`); the labels
  are `entity.<platform>.<key>.state.<state key>`. A text that repeats within one list (WOLF
  has "ON" for 5 and 10) gets the option value: key `on_5`, text "ON (5)" (negative values
  as `minus_N`), registered in its scope as `Ein (5)`. Selects map the state key back to the
  WOLF option key when writing.
- **Placeholders**: installer parameters with a service code are named with `{code}`
  ("Burner switching differential ({code})" → "… (HG01)"). Devices that share a name
  (two BM-2) carry `{index}`.
- **English entity ids**: Home Assistant makes entity ids from the translated names, in its
  own language for the languages in `NATIVE_ENTITY_IDS` (German among them), and prefixes
  them with the device name, which a device `translation_key` resolves in Home Assistant's
  language too. So the integration sets the entity id itself before the entity is added:
  the platform and the slug of the English device name and the English entity name, taken
  from the English translations (`sensor.heating_appliance_boiler_water_temperature` in every
  language). Home Assistant keeps the registered id of an existing unique id, so ids already
  in use stay.
- **Language changes** reach entity and device names on the next reload or restart; state
  labels follow at once (frontend).
- Parameters of a catalog other than the built-in one have no key; they keep the catalog's
  German name.

## Catalog distribution

**Decided: shipped.** `data/catalog.json` and the official client certificate `data/client.pfx`
are in the repository and built into the binary and the Python extension (crate `wism-data`
in `data/`; the catalog is DEFLATE-compressed at build time, about 0.9 MB). Neither the bridge
nor the integration needs files from the user; `--catalog` / `WISM_CATALOG` and
`--client-cert` / `WISM_CLIENT_CERT` replace them.

Both belong to WOLF. They are shipped because both are already public on GitHub:
[zivillian/ism7mqtt](https://github.com/zivillian/ism7mqtt) ships the WOLF XML files the
catalog is generated from and the certificate (`client.pfx`, byte-identical to ours);
[Tom74HH/wolflink-local](https://github.com/Tom74HH/wolflink-local) and
[achmed20/ism7hass](https://github.com/achmed20/ism7hass) ship the same certificate as PEM.
[data/README.md](../data/README.md) has the exact sources and fingerprints. The generator
(`tools/wism-datagen`) stays in the repository, so anyone can regenerate the catalog from the
official installer ([data.md](data.md)).

The options considered before (a user-generated catalog uploaded in the config flow,
generating it from the installer inside the integration, a runtime download, shipping only
facts, asking WOLF) are superseded: each made the setup much harder, while the same data is
already public.

## Repository layout and releases

```
data/                     wism-data crate: catalog.json and client.pfx, built into binary and wheel
crates/wism-py/           PyO3 bindings, maturin project (pyproject.toml), pytest tests
  python/wism/            Python package: __init__.py, _core.pyi, py.typed
custom_components/wism/   Home Assistant integration (manifest.json, config_flow.py, ...)
hacs.json
.cargo/config.toml        PYO3_BUILD_EXTENSION_MODULE=1: the workspace builds without Python
```

- `wism-py` is a workspace member, so `cargo fmt`, `clippy` and `cargo test --workspace` cover
  it, and it shares `Cargo.lock` with the bridge. It has no Rust test target, because a Rust
  test binary would need libpython; its tests are pytest (`crates/wism-py/tests`). Logic
  belongs in the other crates, where Rust tests cover it.
- **CI**: `python` runs `maturin develop` + `pytest` (Python 3.13 via `astral-sh/setup-uv`);
  `wheel` builds the musllinux x86_64 wheel as in a release and runs the tests with it on
  `python:3.13-alpine`, and builds the sdist (it must carry `data/`); `integration` builds
  the library into a Python 3.14 environment and runs the integration's ruff, mypy and
  pytest (`requirements_test.txt`); `home-assistant` runs hassfest and the HACS validation
  (HACS is not blocking while the repository is private).
- **Release** (`release.yml`): a wheel matrix with `PyO3/maturin-action`
  (`musllinux_1_2` and `manylinux_2_17` × x86_64/aarch64, `--zig`) plus the sdist, attached to
  the GitHub release. PyPI comes later as one more job on the same artifacts (Trusted
  Publishing: `environment: pypi`, `id-token: write`, `pypa/gh-action-pypi-publish`). PyPI is
  required before the integration is usable through HACS: Home Assistant installs
  `requirements` from PyPI and picks the right wheel per platform.
- **One version** for the bridge, the Python package and the integration, managed by
  release-please as the root package: `Cargo.toml` (`workspace.package.version`; `wism-py`
  inherits it and maturin takes the wheel version from it) and
  `custom_components/wism/manifest.json` (`$.version`) are `extra-files`. release-please cannot
  rewrite the `wism==X` pin inside `requirements`, so the `sync-release-pr` job in
  `release.yml` sets it (and syncs `Cargo.lock`) on the release PR. Pushes with the
  `GITHUB_TOKEN` start no workflows, so `release.yml` dispatches CI on the release PR branch.
- **HACS** needs a public repository and reads releases by tag. With one version there is one
  tag series (`v…`), so `hacs.json` at the root is enough (no zip release asset). Still needed
  for HACS: a public repository with a description and topics, the `wism` package on PyPI, and
  (for the default HACS list) the domain in `home-assistant/brands`.

## Spike results (2026-12-03)

- `crates/wism-py` (PyO3 0.30.1, pyo3-async-runtimes 0.30.0, `abi3-py313`, maturin 1.x):
  catalog loading, `describe`, `decode`, `encode`, legacy PKCS#12, TLS handshake. 30 pytest
  tests, written first.
- Wheels built locally with `maturin build --release --zig --target …` for
  `x86_64-unknown-linux-gnu` (manylinux_2_17), `x86_64-unknown-linux-musl` (musllinux_1_2),
  `aarch64-unknown-linux-gnu` and `aarch64-unknown-linux-musl`. Also `armv7-unknown-linux-musleabihf`
  (the first attempt failed at the zig link step, a retry succeeded; not needed).
- The musllinux x86_64 wheel was installed into `ghcr.io/home-assistant/home-assistant:stable`
  (2026.12.0, Python 3.14.10, Alpine 3.24). All 30 tests pass there, including:
  - the RC2-40 certificate via the vendored legacy provider;
  - an `AES256-SHA256` TLS 1.2 handshake against Alpine's OpenSSL as server;
  - cancellation that leaves the connection to wism.
- The manylinux x86_64 wheel passes the same 30 tests in `python:3.13-slim` (Debian, 3.13.18).
  The aarch64 wheels were only checked for their ELF machine type: there is no arm64
  emulation on the build host.
- `cargo fmt --all --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`
  and `cargo test --workspace --locked` pass without any Python interpreter on the host and
  with an older one (3.11) as `PYO3_PYTHON`. Clippy 1.100 needed a small fix in
  `wism-model` (`as_chunks`), unrelated to the bindings.

## Decisions (resolved 2026-12-03)

1. PyO3 core (Decision 1): **yes**.
2. Catalog and certificate: **shipped** with the project, with the sources documented
   (`data/README.md`); the generator stays in the repository.
3. **One repository**: `custom_components/wism` lives here, next to the core.
4. Python package `wism`, Home Assistant domain `wism`.
5. **One version** for the bridge, the Python package and the integration (release-please).
6. **PyPI later**: wheels and sdist are built on every release and attached to the GitHub
   release; Trusted Publishing is one job to add.
7. Wheel matrix: musllinux + manylinux for x86_64/aarch64, plus sdist; no macOS wheels (the
   sdist builds with a Rust toolchain).

Still open: defaults for writes (enabled or read-only) and installer parameters (hidden, as
with MQTT).

## Integration (`custom_components/wism`)

User documentation is in the [README](../README.md#home-assistant-integration). The rules of
the quality scale and their status are in `custom_components/wism/quality_scale.yaml`.

- `gateway.py` is the only module that imports `wism`; the integration is type-checked
  against the library's stubs (`mypy --strict`, no override for `wism`).
- The config entry's unique id is `GatewayInfo.identity` at setup, and it never changes;
  devices and entities use `{unique id}_{device_slug}` and `{unique id}_{device_slug}_{key}`.
  The entry also stores every identity the gateway was recognized by (`identities` in the
  entry data). A gateway is the entry's if any of `GatewayInfo.identities` matches any of
  them, so a firmware update that adds a serial number (and so changes `identity`) keeps
  the entry; new identities are added to the data.
- The user step refuses a host and port that is already configured without connecting
  (the gateway accepts one client), also when the host is another name for a configured
  address (the library's lease is per resolved address, so the check would wait for the
  entry). A gateway that matches an entry by any identity updates that entry's address.
- Reconfigure changes host, port and optionally the password (empty keeps the stored
  one). It unloads the entry while it holds the gateway or may take it (loaded, setting
  up, waiting to retry) and reloads it when the flow ends: finished, aborted, closed, or
  cancelled while checking. Further attempts in the same flow find the gateway free.
- Setup: catalog (once per instance, in the executor, behind a lock), connect, identity
  check, detection, device registration (`via_device` from `Device.via`), `start`, then a
  background task that consumes `changes()`. `ConfigEntryNotReady` carries the library's
  `retry_after`. A different gateway at the address raises a `wrong_gateway` repair issue
  and fails setup instead of retrying; another client at the gateway raises
  `already_connected` and retries. A successful setup deletes `wrong_gateway`; deleting the
  entry deletes both issues.
- The hub keeps the states and calls per-entity listeners; a failing listener is logged
  and the stream goes on. Availability follows `Gateway.online` (logged once when lost and
  once when back). When supervision gives up, `LogonRefused` starts reauth and
  `GatewayError` raises the `wrong_gateway` issue; both close the session.
  `InstallationChanged` (a reconnect found other devices or parameters) reloads the entry
  at once: a module that no longer answers goes unavailable instead of showing its last
  values, and new modules appear. Any other end of the stream (not expected from the
  library) reloads the entry after the error's `retry_after`, at least 60 s.
- Entities: numbers never get a device class (see step 1 of the refactoring above), and
  float noise is removed before writing (`1.1 * 50` is written as `55`), while a real step
  violation (`55.5` on a step of 1) is still refused rather than rounded;
  on/off states that are not `bool` are unknown; option texts that repeat within one list
  get their key appended (`ON (10)`), since Home Assistant identifies options by text.
  Read-only mode maps writable parameters to read-only platforms (number and select become
  sensors without a state class, switch becomes binary sensor). Entities that a detected
  device no longer serves are removed from the entity registry; those of devices missing
  from one detection are kept, and such devices can be removed by the user.
- Sampling: the options hold the three intervals and the overrides as
  `{"device_slug/key": class}`, taken from the entity's unique id, so they survive a renamed
  `entity_id`. Changing the options reloads the entry; overrides of entities that are no
  longer served are dropped before `start`.

### Tests

`tests/` at the repository root holds the integration tests
(`pytest-homeassistant-custom-component`). They run the real library against
`wism.testing.FakeGateway` (reference installation, raw telegram words), so the session,
detection, serving, supervision and write validation are the real ones. Only paths the
library never takes (a change stream that ends without `close()` or fails unexpectedly) and
errors the fake cannot produce (TLS) are forced with patches. Tool settings are in the root
`pyproject.toml` (not a package; the library's own `pyproject.toml` is in `crates/wism-py`).

```sh
uv venv -p 3.14 .venv-ha
uv pip install -p .venv-ha/bin/python -r requirements_test.txt maturin
(cd crates/wism-py && VIRTUAL_ENV=$PWD/../../.venv-ha ../../.venv-ha/bin/maturin develop --locked)
.venv-ha/bin/ruff format --check custom_components tests
.venv-ha/bin/ruff check custom_components tests
.venv-ha/bin/mypy
.venv-ha/bin/pytest
```

The newest test harness (0.13.375) is on Home Assistant 2026.10.4, while `hacs.json` asks for
2026.12.0; `ConfigEntryNotReady(retry_after=…)` therefore sets the attribute instead of the
2026.12 argument until a newer harness exists.
