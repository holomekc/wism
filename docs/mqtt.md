# MQTT schema

Prefix `wism` (configurable). One wism instance serves one gateway; its `bridge id`
(default `ism7`) keeps several instances apart in Home Assistant.

| Topic | Payload | Retained |
|---|---|---|
| `wism/bridge/state` | `online` while the gateway connection is up and values flow, else `offline`; also the MQTT last will | yes |
| `wism/bridge/info` | JSON: wism version, catalog source, gateway type and firmware, detected devices | yes |
| `wism/bridge/<bridge id>/inventory` | JSON: the entities announced to Home Assistant, see [Removing entities](#removing-entities) | yes |
| `wism/<device>/<parameter>` | current value, language neutral (see below) | yes |
| `wism/<device>/<parameter>/set` | value to write | no |
| `homeassistant/device/wism_<bridge>_<device>/config` | Home Assistant device discovery | yes |

`<device>` is the device template and index, e.g. `cgb_2_1` (heat generator 1), `bm_2_0`
(control module), `mm_1` (mixer module 1), `mk_bm_2_1` (mixer circuit 1). `<parameter>` is
the WOLF parameter id; it is stable across releases of the WOLF data.

## Values

- Numbers: plain decimal with `.` (`21.5`, `-3`, `64135`). No unit, no rounding beyond the
  data's decimals.
- Option lists: the option key (`0`, `1`, `2`, …), not the text, so automations do not depend
  on the language. Home Assistant shows the translated text via discovery.
- On/off values: `1` / `0`.
- Dates and times: ISO 8601 (`2026-12-03`, `14:30`).
- No value known: the topic is cleared (empty retained message; `mosquitto_sub` shows it as
  `(null)`) instead of publishing a fake `0`. Discovery maps the empty payload to `None`, so
  Home Assistant shows the entity as unknown. Devices mark a missing value with `0x8000` in a
  telegram, `0x80008000` in a 32-bit value.

Values are published when they change. Every value is subscribed: the gateway samples
measured values and states every 60 s, settings (writable values) and counters (energy,
hours, starts) every 5 minutes (`WISM_SETTINGS_SAMPLING_SECS`), and pushes changes. Values
that span several telegrams (32-bit counters such as burner starts, dates) are assembled
from the last known telegrams, so a push that carries only the changed half no longer
produces a wrong value.

## Writing

Publish to `…/set`: a number for numeric parameters, the option key (or its text in the
configured language) for option lists, `1`/`0` for switches. wism checks the range and step
of the WOLF data before writing and publishes the value read back from the device
afterwards. Writes are never retained and never replayed after a reconnect.

## Home Assistant

wism publishes one device-based discovery message per WOLF device. Entity names, option texts
and device names are translated into the configured language (22 languages from the WOLF
data). Mapping:

| WOLF parameter | Home Assistant |
|---|---|
| read-only number | `sensor` with unit, device class, state class and `suggested_display_precision` (the decimals of the WOLF data) |
| writable number | `number` (box) with unit, min, max and step from the WOLF data (no device class, see below) |
| read-only option list | `sensor` with device class `enum` |
| writable option list | `select` |
| read-only on/off | `binary_sensor` |
| writable on/off | `switch` |
| expert parameter | disabled by default, category `diagnostic` / `config` |

Numbers have **no device class** on purpose: with one, Home Assistant converts the value to
the user's unit system (a setpoint of 21.5 °C is shown as 70.7 °F, and 70 °F is written back
as 21.11 °C), and wism refuses values that are off the parameter's step. MQTT numbers have no
display precision option either; Home Assistant shows them with the precision of their step.
Solar statistics have no display precision, as they are not published in their display unit.

Only parameters that exist for the detected devices are published, and each device appears
once per instance, so installations with two mixer modules or a boiler cascade work.

A parameter is writable when the installer may edit it in at least one menu of the WOLF data
(for example the heating curve of a mixer circuit, editable in the BM-2 installer menu).

## Removing entities

The entities of a device can change: a firmware update, a changed configuration of the
heating, or a new release of the WOLF data. Home Assistant keeps an entity that is left out of
a device discovery message; only a component that carries nothing but its `platform` removes
it ([Home Assistant: device discovery](https://www.home-assistant.io/integrations/mqtt/#device-discovery-payload)).
wism therefore remembers what it announced and removes what is gone for good:

- The inventory is kept on the broker itself (retained on `wism/bridge/<bridge id>/inventory`),
  so wism needs no storage of its own. It is read once at startup. It is per bridge id, but
  every wism instance should have a prefix of its own anyway (`wism/bridge/state` is shared
  otherwise).
- Every counted detection (at most one per gateway session) counts the entities of a detected
  device that are no longer served. An entity is removed once it was missed by 3 counted
  detections in a row (`WISM_DISCOVERY_CLEANUP_MISSES`) **and** the first of these misses is
  at least 24 hours old (`WISM_DISCOVERY_CLEANUP_MIN_AGE_SECS`), so a burst of reconnects or a
  restart loop cannot remove anything. It is then announced as `{"platform": "<platform>"}`,
  which removes it from Home Assistant, and its retained value is cleared. From the next
  counted detection on, it is left out. An entity that is served again starts over.
- **A device that is not detected at all is never removed**: a bus device that did not answer
  at startup must not wipe its entities and their settings in Home Assistant. wism logs a
  warning and leaves its discovery and values as they are. If it is gone for good, remove
  the device in Home Assistant and reset the inventory (below) to silence the warning.
- A detection counts only when it is complete and stable:
  - every detection read was answered with data or refused (`ER`): a read answered with
    timeout, busy or an unknown state, an `OK` without data, or a read missing from the
    answer makes it incomplete;
  - every bus device was recognised, and the gateway firmware is known;
  - the gateway refused the same reads as at the detection before. `ER` usually means a
    device does not have a value, but a refusal that comes and goes (a firmware read, say)
    changes what is selected. A changed set of refused reads is recorded and counts from the
    next detection on, so the first detection after an update only records. The first
    detection of a new inventory counts: nothing announced before can be missing;
  - the system clock is set (a Raspberry Pi without a real-time clock starts in 1970 until NTP
    answers).
- Nothing is removed while the inventory cannot be read (no broker connection, subscription
  refused, no answer in time); wism tries again at the next reconnect. A missing inventory
  starts a new one, as does one that is not readable JSON.
- An entity whose platform changed (a sensor that became a number, say) gets its new
  component, and the component of the old platform is removed right away: Home Assistant
  would keep it next to the new one. As both have the same key, the removal goes in a message
  of its own just before the device's discovery message.

Removal reaches Home Assistant only while it runs: an entity removed while Home Assistant is
down stays there as "no longer provided" and can be deleted by hand. Entities that vanished
before wism kept an inventory are not known to it either.

Format (stable, `format` is raised on incompatible changes; times are Unix seconds, refused
reads are `[bus address, service, info number]`):

```json
{"format": 1, "refused_reads": [[8, null, 2751]],
 "devices": {"bm_2_0": {"3101": {"platform": "sensor"},
  "3102": {"platform": "number", "misses": 2, "missing_since": 1800000000},
  "3103": {"platform": "select", "removed": true},
  "3104": {"platform": "number", "replaced": "sensor"}}}}
```

To start over, stop wism and clear the topic
(`mosquitto_pub -r -n -t wism/bridge/ism7/inventory`). `WISM_DISCOVERY_CLEANUP=false`
switches removal off; the inventory is then neither read nor written.
