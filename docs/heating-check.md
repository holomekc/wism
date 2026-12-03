# Heating check (concept)

Deterministic analysis of a WOLF heating system: key figures (KPIs) computed continuously
from live values, rules that turn KPIs into findings, and findings that name the WOLF
parameter to change. Nothing is ever written automatically; wism only recommends.

## Why deterministic works

The questions people ask ("does it cycle too much?", "does it condense?", "is the heating
curve too high?") have established engineering answers based on a handful of measurable
signals. Every finding carries the numbers it is based on, the threshold and the window, so
it can be checked and reproduced. Thresholds are configurable defaults, not magic.

## Signals (per device, from the push/poll stream)

| Signal | Typical CGB-2 parameter |
|---|---|
| burner on/off, operating state | Brennerstatus, Betriebsart |
| modulation | Modulationsgrad |
| boiler flow / return / flue gas | Kesseltemperatur, Rücklauftemperatur, Abgastemperatur |
| boiler setpoint, DHW setpoint/actual | Kesselsolltemperatur, Warmwassersoll/-temperatur |
| outside (raw/averaged) | Außentemperatur, gemittelte Außentemperatur |
| mixer circuit flow / setpoint | Vorlauftemperatur, Mischersolltemperatur |
| counters | Brennerstarts, Betriebsstunden (when the device has them) |
| settings | HG01/02/04/09/15/16/17/25/38/60, heating curve, MI03 … |

Burner starts are derived from on/off transitions when no counter is available (or when the
counter is implausible).

## KPIs (rolling 24 h and 7 d)

- starts per day, starts per burner hour, median and p10 burner run time
- share of burner time in heating vs. DHW mode
- condensing share: burner time with return temperature below the dew point
  (natural gas ≈ 55 °C, configurable)
- mean modulation while running; share of time at minimum modulation (HG02)
- flow/return spread while running
- DHW charges per day, mean duration, boiler temperature during charges
- boiler temperature above mixer demand (relevant for MI03 / HG25 tuning)

## Rules (first set)

| Finding | Condition (defaults) | Recommendation |
|---|---|---|
| Short cycling | median run < 10 min or > 3 starts per burner hour in heating mode | raise HG09 (cycle lock), lower HG04 (max heating output) if mostly at minimum modulation, check HG60/HG01 hysteresis |
| Oversized at part load | > 80 % of heating burner time at HG02 minimum and short runs | lower HG04, consider HG02 if the device allows |
| Poor condensing | condensing share in heating mode < 70 % | lower heating curve / MI02 TV-max, check pump (HG16/HG17, HG38), hydraulic balancing |
| Spread too small | spread < 5 °C at > 50 % modulation | pump too strong: lower HG17 or use ΔT control (HG37/HG38) |
| DHW overheating boiler | boiler > DHW setpoint + 12 °C during charges | lower HG25 (boiler overtemperature during charging) |
| Frequent DHW charges | > 4 charges/day with short duration | increase HG15 (storage hysteresis) |
| Heating curve too high | mixer flow regularly at TV-max or rooms above setpoint (Home Assistant only) | lower curve slope / base point |
| Summer/winter threshold | burner heats on days with mean outdoor temp above the summer switch | check summer/winter changeover and ECO/ABS |

Every rule has: id, inputs, window, minimum data (e.g. ≥ 3 days, ≥ 10 burner starts),
severity (info/warning), the evidence numbers and the parameter(s) concerned with their
current value and allowed range from the WOLF data.

## Output

- MQTT: `wism/analysis/<device>/<kpi>` and `wism/analysis/findings` (JSON list).
- Home Assistant: KPI sensors (diagnostic) and a "Heating check" sensor whose state is the
  number of open findings with the findings as attributes; the native integration later
  maps findings to HA Repairs issues.

## Testing

Rules are pure functions over time series. Tests feed recorded or synthetic series and
assert the findings (TDD fixtures in `crates/wism-core/tests/analysis/`).
