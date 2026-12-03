# Native Home Assistant integration (design record)

Status: **proposed**, with a feasibility spike (`crates/wism-py`). Nothing here is released.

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
- The gateways need TLS 1.2 with static RSA (`AES256-SHA256`, `@SECLEVEL=0`) and a PKCS#12
  client certificate that only OpenSSL's legacy provider can decrypt (RC2-40).
- The WOLF catalog cannot be published (see [Catalog distribution](#catalog-distribution)).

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
WOLF-specific is decided in Rust. Core acceptance is not a near-term goal anyway, because
the catalog cannot be shipped (see below); HACS is the target.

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
- **Async**: `pyo3-async-runtimes` with tokio. One tokio runtime per process, created on
  first use. It should be small (one or two worker threads) because a home server is small.
  Rust futures complete on Home Assistant's event loop through `call_soon_threadsafe`. The
  event loop is never blocked; a test proves this by running a server on the same loop while
  Rust waits.
- **Cancellation**: `future_into_py` drops the Rust future when Python cancels the await.
  Home Assistant cancels all the time: timeouts in flows, entry unloads, shutdown. Dropping a
  gateway session mid-request is exactly the unclean disconnect that can lock a gateway.
  Rule: **gateway work always runs in a spawned tokio task owned by the Rust object; Python
  only awaits a handle.** A cancelled await stops the waiting, not the session. Closing is
  explicit (`await gw.close()`) and bounded (`close_timeout`). The spike follows the rule and
  tests it (`test_cancelling_does_not_drop_the_connection`).
- **Blocking work** (loading a multi-megabyte catalog) releases the GIL. Home Assistant calls
  it through `hass.async_add_executor_job`.

## Proposed Python API

Package `wism` (import name), Rust extension `wism._core`, typed (`py.typed`, `_core.pyi`).
All errors derive from `wism.WismError`.

```python
import wism

# Catalog: blocking, run in an executor.
catalog = wism.Catalog.load(path)               # or Catalog.from_json(text)
catalog.source                                   # "WOLF Smartset 4.0.7"
catalog.languages                                # ["cs", "de", "en", ...]

# Connect: TCP + TLS + logon + system configuration. Raises
#   wism.GatewayUnreachable, wism.LogonRefused(reason="invalid_credentials"|"busy"|...),
#   wism.TlsError (certificate unreadable or wrong password).
gw = await wism.Gateway.connect(
    host, password, cert=pkcs12_bytes, cert_password="...", port=9092,
)
gw.info                  # GatewayInfo(type="ISM7", firmware="...", bus_type="...")

# Detection: three read phases, as the official client (wism-model detect).
installation = await gw.detect(catalog, language="de", expert=False)
for device in installation.devices:      # Device(slug, name, model, sw_version, via)
    for entity in device.entities:      # Entity: key, unique_id, platform, name, unit,
        ...                              #   device_class, state_class, min/max/step,
                                         #   options {key: text}, entity_category,
                                         #   enabled_by_default, display_precision

# Serving: first read, push subscriptions, polling; the session runs in Rust.
await gw.start(installation, poll_interval=60)
async for changes in gw.changes():       # list[Change(device, key, state)]
    ...                                  # state: Decimal | int (option key) | bool | str | None
gw.online                                # False while reconnecting (supervised in Rust)

# Writes: validated against the WOLF data, written, read back.
state = await gw.write(device="cgb_2_0", key="5112", payload="21.5")
#   raises wism.CommandError (read-only, out of range, step, unknown option) before
#   anything is sent, wism.GatewayError if the gateway rejects it or is offline.

await gw.close()         # removes subscriptions, closes TLS cleanly, bounded by a timeout

# Heating check (later): findings from wism-analysis, never applied automatically.
findings = gw.findings()                 # list[Finding(rule, severity, device, evidence)]
```

Notes on the shape:

- **States are typed and ready for Home Assistant**: numbers are `decimal.Decimal`
  (exact, like the official client), on/off values `bool`, option lists the option key
  (`int`), dates/times/programs `str`, no value `None`. The MQTT bridge renders the same
  states as text. The mapping is in Rust (`State::of`, see the refactoring), not in the bindings.
- **Push**: an async iterator (`gw.changes()`) is the simplest contract. Home Assistant runs
  one background task per entry that consumes it, which avoids calling into Python from
  tokio threads. A callback API (`gw.on_change(cb)` via `loop.call_soon_threadsafe`) is the
  alternative if the iterator turns out to be awkward.
- **Supervision stays in Rust**: reconnects, backoff (30 s up to 10 min, 5 min when the
  gateway is busy, 1 h after invalid credentials) and "never replay a write" are the
  existing `supervise` rules. When the first connect fails, Home Assistant retries the setup
  itself. In 2026.12 it waits 5 s, doubling up to 10 min, and honours
  `ConfigEntryNotReady(retry_after=…)`. The integration passes wism's backoff delay as
  `retry_after`, so the gateway's limits win. On top of that, `Gateway.connect` consults a
  **process-wide guard per host**. The guard allows only one connection per gateway at a time;
  a reload waits for the previous `close`. It also remembers the backoff across entry reloads.
- What the spike exposes today (`crates/wism-py`): `Catalog.from_json/load`, `source`,
  `languages`, `translate`, `describe(ptid, writable=, expert=, language=)` → `Entity` with
  the Home Assistant hints, `Entity.decode(raw)` → state, `Entity.encode(payload)` → telegram
  words (validated), `read_service`/`write_service`, `load_identity(pkcs12, password)`,
  `openssl_version()`, and `await handshake(host, port, pkcs12, password)` as the async/TLS
  probe. `describe`, `decode` and `encode` are building blocks. The integration will
  normally use `detect` / `changes` / `write`, which keep bus addresses and service numbers
  inside Rust.

## Rust refactoring (done)

`wism-bridge` used to be tied to MQTT. Steps 1–6 are done; the MQTT bridge behaves as before,
with the existing tests as the safety net:

1. **Neutral entity vocabulary** — done. `Device`, `Entity`, `EntityKind`, `Options` and
   `Category` live in `wism_bridge::entities`; `wism-bridge` no longer depends on
   `wism-mqtt`, and `wism-mqtt` renders the vocabulary as discovery JSON. `EntityKind::Sensor`
   and `EntityKind::Number` carry the display precision (`decimals`), numbers the device
   class (exposed by wism-py as `display_precision` and `device_class`; not published in MQTT
   discovery, whose messages are unchanged).
2. **Typed states** — done. `ValueTracker` emits `Change { device, key, state: Option<State> }`
   with `State::{Number(Decimal), Bool(bool), Key(i64), Text(String)}`, chosen by
   `EntityKind::state_kind()`; `State::of(kind, value)` replaced the spike's `to_state`.
   `Display` renders the MQTT text (`1`/`0`, keys, normalized decimals), tested against the
   old payloads for every kind. An on/off value that is neither 0 nor 1 stays a `Number`
   (MQTT published it as the number before; Home Assistant should treat it as unknown).
3. **Sink-agnostic serving loop** — done. `wism_bridge::serve::serve` emits `SessionEvent`s
   (`Announce(Arc<Served>)`, `Online`, `Changed(Vec<Change>)`, `Refused(Refused)`, `Offline`)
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

Left for the Python API: a `Sink` that forwards events to Python, a `Connector` that hands the
session already opened by `Gateway.connect` to `supervise` before reconnecting on its own,
and `Gateway.write` on top of `Command::with_reply`.

## Home Assistant side

Domain **`wism`**. Core already has `wolflink`, which is WOLF's cloud. Manifest:
`config_flow: true`, `iot_class: local_push`, `integration_type: hub`,
`requirements: ["wism==<version>"]`, `loggers: ["wism"]`.

- **Config flow**
  1. Host, port (9092) and gateway password. Validated by connecting with a timeout (logon
     and system configuration only).
  2. Client certificate (file upload + password).
  3. Catalog (file upload, or a path).

  Then detection runs, and the flow shows what was found ("CGB-2, BM-2, 2 × MM").
  `async_set_unique_id` uses the gateway identity, and the flow aborts if the gateway is
  already configured. The flow also checks that no other client (for example the MQTT bridge)
  is connected: the gateway accepts one LAN client.
  - **Reauth** on `LogonRefused(invalid_credentials)`.
  - **Options flow**: language (defaults to Home Assistant's language if the catalog has it),
    poll interval, installer parameters on/off, writes on/off (read-only mode for cautious
    users).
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
- **Translations**: entity names, option texts and device names come from the catalog at
  runtime, in the configured language (22 languages). Home Assistant's `translation_key`
  mechanism needs translations in the repository, which would publish WOLF texts, so it is
  only used for wism's own strings (config flow, repairs, errors). Select options are the
  translated texts, as with MQTT discovery. Automations should use `entity_id`s, not option
  texts.
- **Diagnostics**: gateway type and firmware, catalog source, detected templates and
  parameter counts, current states, refused writes. Host, passwords, certificate and serial
  numbers are redacted (`async_redact_data`), following the no-private-data rule.
- **Repairs**: heating-check findings from `wism-analysis` become repair issues
  (`ir.async_create_issue`, not fixable, severity from the finding, evidence as
  placeholders). They are deleted when the finding goes away. wism only recommends and never
  writes. Further repair issues: catalog missing or outdated, a detected device the catalog
  does not know, the gateway refusing logon because another client is connected.
- **Tests**: `pytest-homeassistant-custom-component` against a fake gateway exposed by
  wism-py (`wism.testing.FakeGateway`, backed by the fakes the Rust tests already use), so
  integration tests need no heating system.
- **Coexistence with the MQTT bridge**: one gateway has one client. A user runs either the
  bridge or the integration per gateway. Entity unique ids differ between the two, so moving
  from MQTT discovery to the integration creates new entities. Long-term statistics only
  carry over if the user renames the new entities to the old entity ids.

## Catalog distribution

The integration cannot work without the catalog. The data belongs to WOLF (`docs/data.md`)
and must not be in a public repository, a wheel or a release asset. The client certificate
from the official software has the same problem.

| Option | For | Against |
|---|---|---|
| A. User generates `catalog.json` with `wism-datagen` and uploads it in the config flow (status quo of the bridge) | no redistribution; works today | needs the installer, decryption and a decompiler: too hard for most Home Assistant users |
| B. Config flow takes the **official installer** the user downloaded from WOLF and generates the catalog locally (generator compiled into wism-py) | no redistribution; one upload | the generator must work without a decompiler (read the condition expressions from the .NET assembly directly); the decryption passphrase would be in a public repository: **needs a legal check** (circumvention rules) |
| C. Download from a private server at runtime | easy for users | it is redistribution: same legal problem as shipping it |
| D. Ship only facts (telegram numbers, scaling, ranges) without WOLF texts | no copyrighted texts | EU database right may still cover substantial extraction; no translations; needs a legal check |
| E. Ask WOLF for permission to redistribute | clean; would even allow core | depends on WOLF |

**Proposal:** start with A for early adopters, which needs no new legal exposure. In
parallel, ask WOLF (E) and get advice on B. B is the best user experience that does not
redistribute anything. The uploaded files go to the Home Assistant config directory
(`.storage/wism/`). The certificate and passwords go into the config entry data, like every
other integration secret.

## Repository layout and releases

```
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
- **CI** (new job): `maturin develop` + `pytest` on ubuntu-latest (Python 3.13 via
  `astral-sh/setup-uv`); on release a wheel matrix with `PyO3/maturin-action`
  (manylinux/musllinux × x86_64/aarch64, `--zig`) plus the sdist; publishing to PyPI via
  Trusted Publishing. PyPI is required: Home Assistant installs `requirements` from PyPI and
  picks the right wheel per platform.
- **release-please**: a second package for the Python side.

  ```json
  "crates/wism-py": {
    "release-type": "simple",
    "component": "wism-py",
    "package-name": "wism-py",
    "include-component-in-tag": true,
    "extra-files": [
      { "type": "toml", "path": "Cargo.toml", "jsonpath": "$.package.version" }
    ]
  }
  ```

  `wism-py` then gets its own `version` instead of `version.workspace`; maturin takes the
  wheel version from it. Caveat: release-please only counts commits under a package's path,
  but most changes that matter to the wheel are in the core crates. So either link the two
  packages with the `linked-versions` plugin, which keeps the bridge and the Python package
  at the same version (recommended), or keep a single version for everything, which is what
  the spike does today. The root package excludes `crates/wism-py` and `custom_components`
  via `exclude-paths`. The integration's `manifest.json` (`version`, and the `wism==` pin)
  is bumped in the release PR by the existing `sync-lockfile`-style job.
- **HACS** needs a public repository and reads releases by tag. With several tag series in
  one repository (`v…`, `wism-py-v…`), HACS has to be pointed at the right one (`hacs.json`
  with a zip release asset). Otherwise the integration lives in a separate public repository
  that only contains `custom_components/wism` and depends on the `wism` package from PyPI.
  The core stays one codebase either way.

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

## Decisions for the owner

1. Accept the PyO3 core (Decision 1) as the way forward.
2. Catalog and certificate distribution: start with option A; ask WOLF; get legal advice on
   option B.
3. Repository visibility and where the integration lives: HACS and PyPI need public sources.
   Choose `custom_components/` in this repository or a separate public repository.
4. PyPI distribution name (`wism` if available) and Trusted Publishing setup.
5. Versioning: linked versions (recommended), separate, or one version for everything.
6. Defaults: writes enabled or read-only by default; installer parameters hidden by default
   (as with MQTT).
7. Wheel matrix: musllinux + manylinux for x86_64/aarch64 only, plus sdist; macOS wheels for
   developers or not.
