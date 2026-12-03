# Running wism

`wism run` connects to one ISM7 / WOLF Link gateway, detects the installed devices, and
publishes their values to MQTT with Home Assistant discovery. Two one-shot commands help with
setting up and diagnosing, both read-only:

- `wism detect` connects, detects the installation and lists the devices and entities wism
  would serve (`--entities`); `--values` also reads every value once and shows it decoded.
- `wism probe` shows the gateway and bus devices and reads selected raw telegrams.

> A gateway accepts **one LAN client at a time**. Stop every other client (an older bridge,
> the Smartset PC software) before starting wism, or the gateway answers `busy`.

## What wism needs

| | |
|---|---|
| Gateway | host or IP, the gateway password (as in the WOLF app), port 9092 |
| Client certificate | the PKCS#12 client certificate the official client uses, and its password |
| Catalog | `catalog.json`, generated from the official client's data, see [data.md](data.md) |
| MQTT broker | host, port, optional user and password |

## Configuration

Every option is a command line flag and an environment variable.

| Variable | Default | |
|---|---|---|
| `WISM_HOST` | | gateway host or IP |
| `WISM_PORT` | `9092` | |
| `WISM_PASSWORD` | | gateway password |
| `WISM_CLIENT_CERT` | | path of the PKCS#12 client certificate |
| `WISM_CLIENT_CERT_PASSWORD` | | |
| `WISM_GATEWAY_ROOT` | | optional root CA (PEM) to verify the gateway |
| `WISM_CATALOG` | `/data/catalog.json` | |
| `WISM_LANGUAGE` | `en` | language of names and options in Home Assistant |
| `WISM_POLL_SECS` | `300` | how often values without push updates are read |
| `WISM_MQTT_HOST` | `localhost` | |
| `WISM_MQTT_PORT` | `1883` | |
| `WISM_MQTT_USERNAME` / `WISM_MQTT_PASSWORD` | | |
| `WISM_MQTT_PREFIX` | `wism` | root of state and command topics |
| `WISM_DISCOVERY_PREFIX` | `homeassistant` | |
| `WISM_BRIDGE_ID` | `ism7` | distinguishes several bridges on one broker; part of every unique id |
| `RUST_LOG` | `info` | log filter, e.g. `wism=debug` |

## Docker

The image contains only the static binary and runs as user `65534`; the catalog and the
certificate are mounted and must be readable by that user. Without arguments the container
runs `wism run`; pass another command to run it instead, e.g.
`docker run --rm -v ./wism:/data:ro ghcr.io/holomekc/wism detect`.

Images are published to `ghcr.io/holomekc/wism` for:

| Platform | Hardware |
|---|---|
| `linux/amd64` | PCs and servers |
| `linux/arm64` | Raspberry Pi 3, 4, 5 and Zero 2 on a 64-bit OS |
| `linux/arm/v7` | Raspberry Pi 2, 3, 4, 5 on a 32-bit Raspberry Pi OS |
| `linux/arm/v6` | Raspberry Pi Zero / Zero W and Pi 1 |

Docker picks the matching platform automatically.

| Tag | |
|---|---|
| `latest` | the latest release |
| `X.Y.Z`, `X.Y` | a specific release |
| `edge` | the latest commit on `main` that passed CI; for testing before a release |

The same binaries are attached to every GitHub release as `wism-linux-amd64`,
`wism-linux-arm64`, `wism-linux-arm-v7` and `wism-linux-arm-v6`.

```yaml
services:
  wism:
    image: ghcr.io/holomekc/wism:latest
    restart: unless-stopped
    # time to remove subscriptions and close the gateway session cleanly
    stop_grace_period: 1m
    command: run
    environment:
      WISM_HOST: wolf-link.example
      WISM_PASSWORD: ${WISM_PASSWORD}
      WISM_CLIENT_CERT: /data/client.p12
      WISM_CLIENT_CERT_PASSWORD: ${WISM_CLIENT_CERT_PASSWORD}
      WISM_MQTT_HOST: mosquitto
      WISM_LANGUAGE: de
    volumes:
      - ./wism:/data:ro
```

## Behaviour

- **Startup:** logon, system configuration, device detection as in the official client, then
  one read of every value. Values the gateway pushes are subscribed; the rest are polled.
- **Availability:** `wism/bridge/state` is `online` while a gateway session runs and
  `offline` otherwise (also as the MQTT last will), so Home Assistant marks the entities
  unavailable instead of showing stale values.
- **Writes:** `wism/<device>/<key>/set` is checked against the parameter's range, step and
  options before anything is sent, then read back. Refused commands are reported on
  `wism/bridge/error`. Retained commands are ignored, and commands that arrive while no
  gateway session runs are refused, never written later.
- **Reconnects:** 30 s after a failure, doubling up to 10 min; at least 5 min when the
  gateway is busy or still scanning its bus; 1 h after invalid credentials. A session that
  ran for 5 min resets the delay.
- **Shutdown** (SIGTERM, Ctrl-C): subscriptions are removed and the connection is closed
  cleanly, so the gateway accepts the next client right away.

The topic schema is described in [mqtt.md](mqtt.md).
