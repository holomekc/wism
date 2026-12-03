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

## Roles: from WOLF parameters to check inputs

`wism_analysis::roles::resolve(&Catalog, &DeviceTemplate)` finds, for a detected device
template, which parameter (ptid) plays which role; `roles::inputs` turns numeric samples per
ptid (raw list values for lists, see `roles::numeric`) into the `rules::Inputs` of the check.
Everything is derived from the catalog (names, service codes, units, option texts), never from
tables per installation or per template.

Live values are read-only and carry no service code; settings carry one. The rules, in order
of preference:

| Role | Rule |
|---|---|
| generator, burner | list without service code named `Brenner` or `Flamme` (boiler), else `Verdichter` (heat pump), on = the options with text `Ein`. The state lists (`Brennerstatus`, `Verdichterstatus`) are not used. |
| flow | °C, no service code: `Kesseltemperatur`, else `Vorlauftemperatur`, else `Vorlauftemperatur 1` |
| return | °C, no service code: `Rücklauftemperatur` |
| modulation | %, no service code: `Modulationsgrad`, `Aktuelle Brennerleistung`, `Aktuelle Leistungsvorgabe Verdichter`, `Aktuelle angeforderte Geräteleistung`. HG02/HG04 (also %) are settings and never match. |
| DHW setpoint | °C, no service code: `Warmwassersolltemperatur`, else `Speichersolltemperatur` (the effective setpoint, not `… eingestellt`) |
| DHW charging | on while **any** of these is on: a two-option list named `…ventil…` with a `Warmwasser` option (the 3-way valve; the heating/cooling valve of heat pumps has no such option) and the charging pumps `Speicherladepumpe`, `Ladepumpe`, `Schichtladepumpe`, `Schichtenladepumpe` with an `Ein` option. Exact names, because `Speicherentladepumpe` (discharge pump) also ends in `ladepumpe`. Charging is known from the time every one of these signals has a value. |
| HG25 | service code `HG25` with unit °C or K (a temperature difference; both occur) |
| HG40 | service code `HG40`, a list whose option texts are all numbers. **The raw value is not the configuration number:** on CGB-2 raw 6 shows `12`, on FGB raw 1 shows `1`. `inputs` decodes it before the rules see it. |
| gas type (dew point) | service code `HG12` named `Gasart`, LPG = options with `LPG`, `Flüssiggas`, `Propan` or the word `FG` (FGB: `28KW FG`). Variants of a template (FGB has two, chosen by firmware) read the same telegram; a variant that does not know the raw value has no say. LPG gives a dew point of 52 °C; natural gas, an unknown value or variants that disagree give 55 °C. |

Service codes are not unique in meaning across templates: HG12 is the gas type on CGB-2 and
FGB but the device output (`Geräteleistung`) on CGG-3, and a plain number without options on
CGB and CGG-2. Every setting is therefore also checked for its expected shape.

Settings take the value in force at the end of the window. Only boilers feed the check:
`inputs` refuses heat pumps (`Unsupported::HeatPump`, the thresholds are for boilers, see
research §6), devices without a burner signal (`Unsupported::NoBurnerSignal`) and a burner
signal without samples (`Unsupported::NoBurnerSamples`), so "no data" never reads as "the
burner did not run".

### Coverage (WOLF Smartset 4.0.7 catalog)

| Template | burner | flow | return | modulation | DHW setpoint | DHW charging | HG25 | HG40 | gas |
|---|---|---|---|---|---|---|---|---|---|
| CGB-2, CGB-2-3855, CGB-2-75100, MGK-2, TGB-2, TOB | Brenner | Kesseltemperatur | ✓ | Modulationsgrad | Warmwassersoll | Speicherladepumpe (+ 3-Wege-Ventil on CGB-2, + Schichtladepumpe on TOB/TGB-2) | ✓ | ✓ | CGB-2 only |
| CGG-3, FGB | Brenner (expert, polled) | Kesseltemperatur | ✓ | Modulationsgrad | Warmwassersoll | 3-Wege-Ventil | ✓ | ✓ | FGB only |
| COB-2 (two-stage oil) | Brenner | Kesseltemperatur | – | – | Warmwassersoll | Speicher-, Schichtladepumpe | ✓ | ✓ | – |
| CGG-2, CGU-2 | Flamme | Vorlauftemperatur 1 | – | Aktuelle Brennerleistung (expert) | Speichersoll | 3-Wege-Umschaltventil | ✓ | – | – (HG12 without options) |
| CGB | Flamme | Vorlauftemperatur | ✓ | – | Speichersoll | 3-Wege-Umschaltventil | – | – | – |
| COB | Flamme | Kesseltemperatur | – | – | Speichersoll | Lade-, Schichtenladepumpe | ✓ | – | – |
| CHA, FHA, BWL-1S (heat pumps) | Verdichter | Kesseltemperatur | ✓ | Leistungsvorgabe / angeforderte Geräteleistung | Warmwassersoll | 3-Wege-Umschaltventil HZ/WW | – | – | – |

Not covered:

- **R1-2, R3, R21** (boiler controllers): no burner on/off signal, only `HG Status`, whose
  states describe demand, not the flame. Flow, DHW setpoint and HG25 resolve.
- **BWS-1, BWL-1, BWW-1** (older heat pumps): abbreviated names (`T_Vorlauf`, `T_Rücklauf`,
  `3WUV HZ/WW`) and only a state list (`Status Wärmepumpe`).
- Modules (BM, BM-2, MM, KM, SM1/2, …), ventilation (CWL, CWL-2), WRS controllers (Modbus,
  not supported) and the CHP module: no heat generator. Their parameters may still match
  single roles (MM has a flow temperature and charging pumps), which is harmless because the
  check runs only for templates with a generator.

Where a rule's input is missing, the rule stays silent (e.g. no condensing share on COB-2).
Expert-only parameters are polled, not pushed, so on CGG-3 and FGB the burner runs are only as
precise as the poll interval.

The coverage table is asserted by `crates/wism-analysis/tests/roles_catalog.rs` (ignored by
default, run with `WISM_CATALOG=… cargo test -p wism-analysis -- --ignored`).

Open points:

- The bridge does not evaluate remove conditions yet, so all variants of a parameter are
  sampled. The roles cope for HG12 (see above); the other roles have one parameter per
  template in the current catalog.
- Combi boilers (CGB-2 with DHW configuration "combi", no storage) move the 3-way valve for
  every tap. Those runs are rightly kept out of the heating KPIs, but the DHW charge rules
  (frequent charges → HG15) assume a storage tank. The DHW configuration (hidden
  `BUSCONFIG_Warmwasserkonfiguration` on CGB-2) is not a role yet.
- The data hygiene of research §0.5 (excluding chimney sweep, frost protection, calibration
  and faults via `Betriebsart`) is not mapped yet.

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
assert the findings (`crates/wism-analysis/tests/`).
