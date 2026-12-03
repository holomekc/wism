# MQTT schema

Prefix `wism` (configurable). One wism instance serves one gateway; its `bridge id`
(default `ism7`) keeps several instances apart in Home Assistant.

| Topic | Payload | Retained |
|---|---|---|
| `wism/bridge/state` | `online` while the gateway connection is up and values flow, else `offline`; also the MQTT last will | yes |
| `wism/bridge/info` | JSON: wism version, catalog source, gateway type and firmware, detected devices | yes |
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
- No value known: the topic is cleared (empty retained message) instead of publishing a fake
  `0`.

Values are published when they change. Values that span several telegrams (32-bit counters
such as burner starts, dates) are assembled from the last known telegrams, so a push that
carries only the changed half no longer produces a wrong value.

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
| writable number | `number` (box) with unit, device class, min, max and step from the WOLF data |
| read-only option list | `sensor` with device class `enum` |
| writable option list | `select` |
| read-only on/off | `binary_sensor` |
| writable on/off | `switch` |
| expert parameter | disabled by default, category `diagnostic` / `config` |

Numbers get the device class that a sensor of the same unit gets (`temperature`, `pressure`,
`power`, ...), so Home Assistant converts and shows them like the sensors. MQTT numbers have
no display precision option; Home Assistant shows them with the precision of their step.
Solar statistics have no display precision, as they are not published in their display unit.

Only parameters that exist for the detected devices are published (the same selection as
the official client), and each device appears once per instance, so installations with two
mixer modules or a boiler cascade work.

A parameter is writable when the installer can edit it in the official client in at least one
menu. Many parameters appear in several menus, display-only in one and editable in another
(for example the heating curve of a mixer circuit in the BM-2 installer menu).
