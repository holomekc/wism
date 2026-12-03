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
- A **native Home Assistant integration** without MQTT is being designed.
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
