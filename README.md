<div align="center">

<img src="https://raw.githubusercontent.com/holomekc/wism/main/custom_components/wism/brand/icon@2x.png" alt="wism" width="128">

# wism

**WOLF heating systems in Home Assistant: local, no cloud.**

[![CI](https://github.com/holomekc/wism/actions/workflows/ci.yml/badge.svg)](https://github.com/holomekc/wism/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/holomekc/wism)](https://github.com/holomekc/wism/releases/latest)
[![PyPI](https://img.shields.io/pypi/v/wism)](https://pypi.org/project/wism/)
[![License](https://img.shields.io/github/license/holomekc/wism)](LICENSE)
[![Home Assistant](https://img.shields.io/badge/Home%20Assistant-2026.12%2B-41BDF5?logo=homeassistant&logoColor=white)](https://www.home-assistant.io/)

</div>

wism talks to ISM7 / WOLF Link gateways and works for any WOLF installation. Pick one way to
run it per gateway:

| | |
|---|---|
| **Home Assistant integration** (preview) | native, no MQTT broker needed |
| **MQTT bridge** | one static binary or a small Docker image, with Home Assistant discovery |

Both share the same Rust core; the integration uses it through the `wism` Python package.

## Features

- **Device detection**: heat generators, control and mixer modules, solar, ventilation; only
  the parameters each device really has.
- **Every value as an entity**, with translated names and options and availability that
  follows the gateway.
- **Safe writes**: checked against range, step and options, then read back. Retained or late
  commands are never written.
- **Gateway friendly**: one request in flight, clean shutdown, back-off on reconnect, so the
  gateway does not lock up.
- **Heating check** (in development): findings about cycling, condensing, hot water and
  legionella, with the numbers behind them. wism only recommends, it never changes settings.

> [!IMPORTANT]
> The gateway accepts **one LAN client at a time**. Stop any other client first, and use
> either the integration or the MQTT bridge for a gateway, not both.

## Home Assistant integration

**Install** with [HACS](https://hacs.xyz): *HACS → ⋮ → Custom repositories*, add
`https://github.com/holomekc/wism` as type *Integration*, install **WOLF ISM7 (local)** and
restart Home Assistant.

**Configure**: *Settings → Devices & services → Add integration → WOLF ISM7 (local)*, then
enter the gateway's host, port (`9092`) and password. The integration finds the WOLF devices
and creates their entities. Values are pushed by the gateway; nothing is polled. Names follow
Home Assistant's language; entity ids are English in every language. Use *Reconfigure* on the
entry after a new address or password.

<details>
<summary><b>Options</b> (<i>Configure</i> on the entry)</summary>

| Option | |
|---|---|
| Installer parameters | also create them, disabled by default |
| Read-only mode | never write; writable parameters become sensors |
| Sampling | how often the gateway reads the important live values, the other live values, and settings and counters (60 / 60 / 300 s, at least 10 s); a second step moves single entities to another class. Bus load: [docs/running.md](docs/running.md#sampling) |

</details>

<details>
<summary><b>When the gateway is offline</b></summary>

Entities become unavailable. The gateway's *Connectivity* sensor stays available and shows
`off` with the reason (unreachable, TLS, logon refused) and when the next attempt follows. A
repair issue appears after 30 minutes offline. Modules added to the heating system are found
when the gateway reconnects or the entry is reloaded.

</details>

**Remove**: *Settings → Devices & services → WOLF ISM7 (local) → ⋮ → Delete*, then remove the
integration in HACS.

## MQTT bridge

See what wism finds (read-only):

```sh
docker run --rm -e WISM_HOST=wolf-link.example -e WISM_PASSWORD ghcr.io/holomekc/wism detect
```

Run the bridge; Home Assistant picks the devices up through MQTT discovery:

```yaml
services:
  wism:
    image: ghcr.io/holomekc/wism:latest
    restart: unless-stopped
    stop_grace_period: 1m
    environment:
      WISM_HOST: wolf-link.example
      WISM_PASSWORD: ${WISM_PASSWORD}
      WISM_MQTT_HOST: mosquitto
      WISM_LANGUAGE: en
```

Images for `linux/amd64`, `linux/arm64`, `linux/arm/v7` and `linux/arm/v6` (PCs, servers and
every Raspberry Pi); the same binaries are attached to each
[release](https://github.com/holomekc/wism/releases).

<details>
<summary><b>Main settings</b></summary>

| Variable | Default | |
|---|---|---|
| `WISM_HOST` | | gateway host or IP |
| `WISM_PORT` | `9092` | |
| `WISM_PASSWORD` | | gateway password |
| `WISM_LANGUAGE` | `en` | language of names and options in Home Assistant |
| `WISM_MQTT_HOST` / `WISM_MQTT_PORT` | `localhost` / `1883` | |
| `WISM_MQTT_USERNAME` / `WISM_MQTT_PASSWORD` | | |
| `WISM_MQTT_PREFIX` | `wism` | root of state and command topics; give every instance its own |
| `WISM_BRIDGE_ID` | `ism7` | distinguishes several bridges on one broker |

All settings, sampling, certificates and image tags: [docs/running.md](docs/running.md).

</details>

## Documentation

| | |
|---|---|
| [Running wism](docs/running.md) | commands, configuration, Docker, behaviour |
| [MQTT schema](docs/mqtt.md) | topics, values, writing |
| [Heating check](docs/heating-check.md) | key figures, rules, recommendation tiers |
| [Home Assistant integration](docs/ha-integration.md) | design record |
| [Architecture](docs/architecture.md) | crates and boundaries |

## Development

Rust workspace in `crates/`, the integration in `custom_components/wism`, its tests in
`tests/`. Before a PR:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

The Python checks (ruff, mypy, pytest against the library built with maturin) run in
[CI](.github/workflows/ci.yml). Commits follow
[Conventional Commits](https://www.conventionalcommits.org/); release-please cuts the releases.

## Disclaimer

- Provided **as is, without warranty**. Use at your own risk.
- Not affiliated with or endorsed by WOLF GmbH.
- **You change heating settings at your own risk.** Installer settings belong to a heating
  installer.
- Heating-check findings are **information, not instructions**. Hygiene rules for your
  building (e.g. DVGW W 551, Trinkwasserverordnung) and your installer take precedence.

## License

[MIT](LICENSE). The WOLF data in [`data/`](data/README.md) belongs to WOLF GmbH.
