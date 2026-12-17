# wism

wism bridges WOLF heating systems (ISM7 / WOLF Link gateways) to MQTT and Home Assistant:
local, without a cloud, for any WOLF installation.

## Features

- **Device detection**: heat generators, control and mixer modules, solar, ventilation;
  only the parameters each device really has.
- **MQTT** with **Home Assistant discovery**: every value as an entity, translated names and
  options (`WISM_LANGUAGE`), availability when the gateway is offline.
- **Safe writes**: checked against range, step and options before they are sent, then read
  back. Retained or late commands are never written.
- **Gateway friendly**: one request in flight, clean shutdown, back-off on reconnect, so the
  gateway does not lock up.
- **Heating check** (in development): findings about cycling, condensing, hot water and
  legionella, with the numbers behind them. wism only recommends, it never changes settings.
- A **native Home Assistant integration** (preview) that needs no MQTT broker.
- One static binary or a small Docker image for PCs, servers and every Raspberry Pi.

## Quick start

You need the gateway's host and password and an MQTT broker. The gateway accepts one LAN
client at a time, so stop any other client first.

See what wism finds (read-only):

```sh
docker run --rm -e WISM_HOST=wolf-link.example -e WISM_PASSWORD ghcr.io/holomekc/wism detect
```

Run the bridge:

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

Home Assistant picks the devices up through MQTT discovery.

## Home Assistant integration

A native integration (preview) connects Home Assistant to the gateway directly, without
MQTT. Use either the integration or the MQTT bridge for a gateway, not both.

**Install** with [HACS](https://hacs.xyz): *HACS → ⋮ → Custom repositories*, add
`https://github.com/holomekc/wism` as type *Integration*, install **WOLF ISM7 (local)** and
restart Home Assistant.

**Configure**: *Settings → Devices & services → Add integration → WOLF ISM7 (local)*. Enter
the gateway's host, port (9092) and password. The integration finds the WOLF devices and
creates their entities. Values are pushed by the gateway; nothing is polled. Entities are unavailable while the gateway is offline; the gateway's *Connectivity* sensor stays available, shows `off` with the reason (unreachable, TLS, logon refused) and when the next attempt follows, and a repair issue appears after 30 minutes offline. Names follow Home Assistant's language; entity ids are English in every language. If the gateway gets a new
address or password, use *Reconfigure* on the entry.

**Options** (*Configure* on the entry):

- *Installer parameters*: also create them, disabled by default.
- *Read-only mode*: never write; writable parameters become sensors.
- *Sampling*: how often the gateway reads the important live values, the other live values,
  and settings and counters (60 / 60 / 300 s, at least 10 s), and a second step that moves
  single entities to another class. See [docs/running.md](docs/running.md#sampling) for the
  bus load.

**Remove**: *Settings → Devices & services → WOLF ISM7 (local) → ⋮ → Delete*, then remove
the integration in HACS.

Limitations: the gateway accepts one local client at a time. Modules added to the heating
system are found when the gateway reconnects or the entry is reloaded.

## Documentation

- [Running wism](docs/running.md): commands, configuration, Docker, behaviour
- [MQTT schema](docs/mqtt.md): topics, values, writing
- [Heating check](docs/heating-check.md): key figures, rules, recommendation tiers
- [Native Home Assistant integration](docs/ha-integration.md): design record
- [Architecture](docs/architecture.md)

## Disclaimer

- Provided **as is, without warranty** ([MIT license](LICENSE)). Use at your own risk.
- Not affiliated with or endorsed by WOLF GmbH.
- **You change heating settings at your own risk.** Installer settings belong to a heating
  installer.
- Heating-check findings are **information, not instructions**. Hygiene rules for your
  building (e.g. DVGW W 551, Trinkwasserverordnung) and your installer take precedence.

## License

[MIT](LICENSE). The WOLF data in [`data/`](data/README.md) belongs to WOLF GmbH.
