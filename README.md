# wism

wism bridges WOLF heating systems (ISM7 / WOLF Link gateways) to MQTT and Home Assistant. It
talks to the gateway on your LAN, the way the official WOLF Smartset software does, and works
for any WOLF installation: devices and parameters come from the official WOLF data, not
from tables for one house.

## Features

- **Device detection** as in the official client: heat generators, control and mixer
  modules, solar, ventilation.
- **MQTT** with **Home Assistant discovery**: every value as an entity, translated names and
  options (`WISM_LANGUAGE`), availability when the gateway is offline.
- **Safe writes**: a value is checked against the range, step and options of the WOLF data
  before it is sent, and read back afterwards. Retained or late commands are never written.
- **Gateway friendly**: one request in flight, clean shutdown, back-off on reconnect, so the
  gateway does not lock up.
- **Heating check** (in development): deterministic findings about cycling, condensing, DHW
  and drinking-water hygiene, each with the numbers it is based on. wism only recommends; it
  never changes a setting by itself.
- A **native Home Assistant integration** without MQTT is being designed.
- One static binary or a small Docker image for PCs, servers and every Raspberry Pi.

## Quick start

You need the gateway's host and password (as in the WOLF app) and an MQTT broker. Stop any
other client of the gateway first: it accepts one LAN client at a time.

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

## WOLF data

wism ships a catalog generated from the data files of the official WOLF Smartset PC
software, and the client certificate of the official client, which the gateways require.
Both belong to WOLF GmbH and are already public; see [docs/data.md](docs/data.md) for the
sources and how to regenerate the catalog.

## Disclaimer

- wism is provided **as is, without warranty** of any kind (MIT license). Use it at your own
  risk.
- wism is an independent project and **not affiliated with or endorsed by WOLF GmbH**. WOLF
  and WOLF Link are names of WOLF GmbH.
- Writes go to a real heating system. wism keeps values within what the WOLF data allows,
  but it does not know your system: **you change settings at your own risk**. Settings
  behind the installer level belong to a qualified heating installer.
- Findings of the heating check are **information, not instructions**. They do not replace
  a qualified heating installer.
- **Drinking water:** hot-water and legionella findings never override the hygiene rules
  that apply to your building (e.g. DVGW W 551, and the Trinkwasserverordnung for rented or
  large systems) or the advice of your installer. Hot water at 60 °C and above scalds.

## License

MIT. The WOLF data in `data/` belongs to WOLF GmbH (see [data/README.md](data/README.md)).
