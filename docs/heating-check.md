# Heating check (concept)

Deterministic analysis of a WOLF heating system: key figures (KPIs) computed continuously
from live values, rules that turn KPIs into findings, and findings that name the WOLF
parameter to change. Nothing is ever written automatically; wism only recommends.

## Why deterministic works

The questions people ask ("does it cycle too much?", "does it condense?", "is the heating
curve too high?") have established engineering answers based on a handful of measurable
signals. Every finding carries the numbers it is based on, the threshold and the window, so
it can be checked and reproduced. Thresholds are configurable defaults, not magic.

The sourced background for the rules (thresholds, WOLF defaults, literature) is in
[research/heating-tuning.md](research/heating-tuning.md).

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
| settings | HG01/02/04/08/09/15/16/17/22/25/37/38/40/60, MI02/MI03, BM-2 heating curve points |
| BM-2 heating curve | base temperature (Sockeltemperatur), curve start point (Startpunkt Heizkurve), design outdoor temperature (Normaußentemperatur), flow temperature at design outdoor temperature (Vorlauftemperatur bei Normaußentemperatur), temperature adjustment (Temperaturanpassung), saving factor (Sparfaktor) |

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
- boiler overtemperature during DHW charges: median of boiler flow − DHW setpoint in the
  second half of each charge, compared with HG25
- boiler temperature above mixer demand (relevant for MI03 tuning)

## Rules (first set)

| Finding | Condition (defaults) | Recommendation |
|---|---|---|
| Short cycling | median run < 10 min or > 3 starts per burner hour in heating mode | lower the heating curve first, raise HG09 (cycle lock) only if the off periods are bound by it, lower HG04 (max heating output) if mostly at minimum modulation, check HG60/HG01/HG33 hysteresis |
| Oversized at part load | > 80 % of heating burner time at HG02 minimum and short runs | lower HG04 and raise HG09 as for short cycling; report the structural oversizing (HG02 is never recommended, see Tier X) |
| Poor condensing | condensing share in heating mode < 70 % | lower heating curve / MI02 TV-max, check pump (HG16/HG17, HG37/HG38), hydraulic balancing |
| Spread too small | spread < 5 °C at > 50 % modulation; **skipped for HG40 = 02, 11 or 12** (the boiler pump feeds mixers, a hydraulic separator or a plate exchanger, so the boiler spread reflects the primary loop) | pump too strong: lower HG17, or switch HG37 to spread control ("Spreizung") with HG38 = 15–20 °C |
| DHW overheating boiler | boiler overtemperature during charges > HG25 + 3 °C (HG25 = boiler overtemperature over the DHW setpoint during charging, default 15 °C) | overtemperature not explained by the setting: check the sensor and HG22 |
| Boiler overtemperature during charges (optimisation) | HG25 ≥ 15 °C and median charge duration < 30 min | info: HG25 = 10 °C gives a lower return and flue-gas temperature at the cost of longer charges; never below about 8 °C |
| Frequent DHW charges | > 4 charges/day with short duration | increase HG15 (storage hysteresis) |
| Heating curve too high | mixer flow regularly at TV-max or rooms above setpoint (Home Assistant only) | lower the curve in 2–3 °C steps: Temperaturanpassung −1 (user level), or flow temperature at design outdoor temperature −3 °C; lower the base temperature if too warm in all weather, the design-point flow temperature if too warm only in cold weather |
| Summer/winter threshold | burner heats on days with mean outdoor temp above the summer switch | check summer/winter changeover and ECO/ABS |

The BM-2 heating curve is defined by four points, not by a slope: base temperature
(Sockeltemperatur, default 20 °C), curve start point (default 18 °C outdoor), design outdoor
temperature (default −16 °C) and the flow temperature at the design outdoor temperature
(default 55 °C direct circuit, 35 °C mixer circuit). Temperaturanpassung (−4…+4) shifts the
curve in parallel by (design flow − base temperature)/10 per step. Recommendations name these
points; a "slope" only exists on the old BM module.

HG38 is the flow/return spread setpoint and is only used when HG37 (pump control type) is set
to spread control ("Spreizung"). Its default is 15 °C on CGB-2-14/20/24 and 20 °C on
CGB-2-38/55.

Every rule has: id, inputs, window, minimum data (e.g. ≥ 3 days, ≥ 10 burner starts),
severity (info/warning), the evidence numbers, the recommendation tier and the parameter(s)
concerned with their current value and allowed range from the WOLF data.

## Recommendation tiers

- **Tier U (user):** BM-2 user-level settings (Temperaturanpassung, Sparfaktor, summer/winter
  changeover, ECO/ABS, DHW setpoint, time programmes).
- **Tier F (installer level, low risk):** reversible comfort or efficiency parameters (HG01,
  HG04, HG09, HG15, HG16/17/37/38, HG25, HG33, HG60, MI03, A07, A12). The finding always
  states the old value, the proposed value and the rollback value; one change at a time; an
  observation period of ≥ 7 days (≥ 2 days for curve steps); the same rule re-evaluates
  afterwards and suggests a rollback if the KPI did not improve by at least 20 %.
- **Tier X (never recommended automatically, only reported):**
  - gas side and combustion: HG02 (minimum output), HG12 (gas type), HG43 (IO base
    value / CO2), HG44 (gas valve offset), HG45 (flue length adaptation), HG47/HG49 (CO2
    setting), any gas pressure or flue work
  - safety functions: HG13/HG14 when set to flue damper, external fault or external
    ventilation; HG10 (eBus address); HG40 (system configuration); raising HG08 or HG22;
    lowering A09 (frost protection); resetting lockout faults
  - underfloor heating / screed: raising MI02; starting or stopping MI04 (screed drying)
  - hygiene: DHW above 65 °C or below 50 °C; disabling A07 (anti-legionella) when the DHW
    setpoint is below 60 °C; thermal disinfection at 70 °C; switching off circulation in
    large systems
  - hydraulics: TRV presettings, hydraulic balancing, pump replacement, water fill or
    treatment (VDI 2035); these are installer recommendations
  - structural changes ("replace boiler", "add buffer"): information only

## Output

- MQTT: `wism/analysis/<device>/<kpi>` and `wism/analysis/findings` (JSON list).
- Home Assistant: KPI sensors (diagnostic) and a "Heating check" sensor whose state is the
  number of open findings with the findings as attributes; the native integration later
  maps findings to HA Repairs issues.

## Testing

Rules are pure functions over time series. Tests feed recorded or synthetic series and
assert the findings (TDD fixtures in `crates/wism-core/tests/analysis/`).
