# Heating check (concept)

Deterministic analysis of a WOLF heating system: key figures (KPIs) computed continuously
from live values, rules that turn KPIs into findings, and findings that name the WOLF
parameter to change. Nothing is ever written automatically; wism only recommends.

> **No warranty.** The heating check is provided as is, without warranty (MIT license). Its
> findings are information: they do not replace a qualified heating installer, and you change
> settings at your own risk. wism is not affiliated with WOLF. For drinking water, the hygiene
> rules for your building (e.g. DVGW W 551, and the Trinkwasserverordnung for rented or large
> systems) and your installer take precedence over any finding. Every finding carries this
> as data (see [Notices](#notices)).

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
template, which parameter (ptid) plays which role. `roles::boiler_inputs` and
`roles::hygiene_inputs` turn numeric samples per ptid (raw list values for lists, see
`roles::numeric`) into the inputs of the two rule groups (`rules::BoilerInputs`,
`rules::HygieneInputs`); `check::run` does both and applies the
[configuration](#configuration). Everything is derived from the catalog (names, service codes, units, option texts), never from
tables per installation or per template.

Live values are read-only and carry no service code; settings carry one. Only a template's
own parameters count: dependent references (the DHW system views `WWSystem_BM-2` and
`WWSystem_RM-2` list the storage temperatures of every heat generator) are values of other
devices and would report each storage twice. The rules, in order of preference:

| Role | Rule |
|---|---|
| generator, burner | list without service code named `Brenner` or `Flamme` (boiler), else `Verdichter` (heat pump), on = the options with text `Ein`. The state lists (`Brennerstatus`, `Verdichterstatus`) are not used. |
| flow | °C, no service code: `Kesseltemperatur`, else `Vorlauftemperatur`, else `Vorlauftemperatur 1` |
| return | °C, no service code: `Rücklauftemperatur` |
| modulation | %, no service code: `Modulationsgrad`, `Aktuelle Brennerleistung`, `Aktuelle Leistungsvorgabe Verdichter`, `Aktuelle angeforderte Geräteleistung`. HG02/HG04 (also %) are settings and never match. |
| DHW setpoint | °C, no service code: `Warmwassersolltemperatur`, else `Speichersolltemperatur`, else `T_WWasser soll` (older heat pumps) (the effective setpoint, not `… eingestellt`) |
| DHW temperature | °C, no service code: `Warmwassertemperatur`, else `Speichertemperatur`, else `T_WWasser` (older heat pumps) (the storage sensor; not `Auslauftemperatur Warmwasser`, the outlet of a combi boiler) |
| DHW charging | on while **any** of these is on: a two-option list named `…ventil…` with a `Warmwasser` option (the 3-way valve; the heating/cooling valve of heat pumps has no such option) and the charging pumps `Speicherladepumpe`, `Ladepumpe`, `Schichtladepumpe`, `Schichtenladepumpe` with an `Ein` option. Exact names, because `Speicherentladepumpe` (discharge pump) also ends in `ladepumpe`. Charging is known from the time every one of these signals has a value. |
| HG23 | service code `HG23` with unit °C (maximum DHW temperature) |
| HG25 | service code `HG25` with unit °C or K (a temperature difference; both occur) |
| HG40 | service code `HG40`, a list whose option texts are all numbers. **The raw value is not the configuration number:** on CGB-2 raw 6 shows `12`, on FGB raw 1 shows `1`. `boiler_inputs` decodes it before the rules see it. |
| gas type (dew point) | service code `HG12` named `Gasart`, LPG = options with `LPG`, `Flüssiggas`, `Propan` or the word `FG` (FGB: `28KW FG`). Variants of a template (FGB has two, chosen by firmware) read the same telegram; a variant that does not know the raw value has no say. LPG gives a dew point of 52 °C; natural gas, an unknown value or variants that disagree give 55 °C. |
| anti-legionella (A07) | service code `A07`, a list with an `Aus` option; on = every other option (a weekday or `Täglich`). Without `Aus` the role does not resolve, as off would be unknown. |
| anti-legionella start (A23) | service code `A23` with control `TimeInput`. A time of day, not a sample: the ptid lets a client show the start time next to the anti-legionella findings (they name `A23`). |

Service codes are not unique in meaning across templates: HG12 is the gas type on CGB-2 and
FGB but the device output (`Geräteleistung`) on CGG-3, and a plain number without options on
CGB and CGG-2. Every setting is therefore also checked for its expected shape.

A07 and A23 live on the control module (BM, BM-2), a device of its own, not on the heat
generator. `Roles::with_dhw_controller(&controller_roles)` takes them over into the roles of
the heat generator (only where the generator has none); the samples of both devices then go
into the one map passed to `roles::hygiene_inputs` (ptids are unique across templates).

Settings take the value in force at the end of the window. The rules come in two groups, each
with its own inputs and its own reasons (`roles::Unsupported`) not to run, so "no data" never
reads as "fine":

| Group | Rules | Runs for | Refused with |
|---|---|---|---|
| `boiler` | cycling, condensing, spread, DHW charges, HG25 | boilers with samples of their burner signal | `HeatPump` (the thresholds are for boilers, research §6), `NoBurnerSignal`, `NoBurnerSamples` |
| `dhw_hygiene` | `dhw_temperature_*`, `anti_legionella_*` | every device with samples of a DHW storage temperature: boilers, heat pumps, boiler controllers, modules that charge a storage | `NoDhwTemperature` (no storage sensor in the template, e.g. control modules), `NoDhwSamples` (also a combi boiler whose storage sensor is removed) |

### Coverage (WOLF Smartset 4.0.7 catalog)

| Template | burner | flow | return | modulation | DHW setpoint | DHW temperature | DHW charging | HG23 | HG25 | HG40 | gas |
|---|---|---|---|---|---|---|---|---|---|---|---|
| CGB-2, CGB-2-3855, CGB-2-75100, MGK-2, TGB-2, TOB | Brenner | Kesseltemperatur | ✓ | Modulationsgrad | Warmwassersoll | Warmwassertemperatur | Speicherladepumpe (+ 3-Wege-Ventil on CGB-2, + Schichtladepumpe on TOB/TGB-2) | – | ✓ | ✓ | CGB-2 only |
| CGG-3, FGB | Brenner (expert, polled) | Kesseltemperatur | ✓ | Modulationsgrad | Warmwassersoll | Warmwassertemperatur | 3-Wege-Ventil | ✓ | ✓ | ✓ | FGB only |
| COB-2 (two-stage oil) | Brenner | Kesseltemperatur | – | – | Warmwassersoll | Warmwassertemperatur | Speicher-, Schichtladepumpe | – | ✓ | ✓ | – |
| CGG-2, CGU-2 | Flamme | Vorlauftemperatur 1 | – | Aktuelle Brennerleistung (expert) | Speichersoll | Speichertemperatur | 3-Wege-Umschaltventil | ✓ | ✓ | – | – (HG12 without options) |
| CGB | Flamme | Vorlauftemperatur | ✓ | – | Speichersoll | Speichertemperatur | 3-Wege-Umschaltventil | – | – | – | – |
| COB | Flamme | Kesseltemperatur | – | – | Speichersoll | Speichertemperatur | Lade-, Schichtenladepumpe | ✓ | ✓ | – | – |
| CHA, FHA, BWL-1S (heat pumps) | Verdichter | Kesseltemperatur | ✓ | Leistungsvorgabe / angeforderte Geräteleistung | Warmwassersoll | Warmwassertemperatur | 3-Wege-Umschaltventil HZ/WW | – | – | – | – |

The CGB-2 family has no HG23 in the WOLF data (the CGB-2 manual lists it with a default of
65 °C), so `anti_legionella_hg23` cannot speak there.

Control modules (no heat generator): A07 resolves on **BM** and **BM-2**, A23 on **BM-2**
only. The RM-2 has an anti-legionella switch under service code `P11` (`Aus`/`Ein`),
which is not a role yet.

#### DHW hygiene coverage

Every template with a DHW storage temperature feeds the `dhw_hygiene` group. What each rule
needs besides it: the setpoint rules (`dhw_temperature_high`, `anti_legionella_off` and the
setpoint part of `dhw_temperature_low`) the DHW setpoint **and** DHW charging (the setpoint
is the one the storage is charged to); `anti_legionella_hg23` A07 and HG23;
`anti_legionella_not_reached` A07. A07 comes from the BM/BM-2 (`with_dhw_controller`).

| Template | heat source | DHW temperature | DHW setpoint | DHW charging | HG23 | rules that can speak |
|---|---|---|---|---|---|---|
| CGB-2, CGB-2-3855, CGB-2-75100, MGK-2, TGB-2, TOB, COB-2, CGB | boiler | Warmwasser-/Speichertemperatur | ✓ | ✓ | – | all but `anti_legionella_hg23` |
| CGG-3, FGB, CGG-2, CGU-2, COB | boiler | Warmwasser-/Speichertemperatur | ✓ | ✓ | ✓ | all |
| CHA, FHA, BWL-1S | heat pump | Warmwassertemperatur | ✓ | ✓ | – | all but `anti_legionella_hg23` |
| BWS-1, BWL-1, BWW-1 | heat pump (no on/off signal) | T_WWasser | ✓ | – | – | `dhw_temperature_low` (measured), `anti_legionella_not_reached` |
| R1-2, R3, R21 | boiler controller | Speichertemperatur | ✓ | – | ✓ | `dhw_temperature_low` (measured), `anti_legionella_hg23`, `anti_legionella_not_reached` |
| MM | mixer module charging a storage | Warmwassertemperatur | ✓ | Speicherladepumpe | – (MI21 is its own maximum) | all but `anti_legionella_hg23` |
| KM | cascade module | Warmwassertemperatur | – | Speicherladepumpe | – | `dhw_temperature_low` (measured), `anti_legionella_not_reached` |

DHW charging does not resolve on R1-2/R3/R21 and BWS-1/BWL-1/BWW-1: their only hint is a state
list (`HG Status` states such as `15 - Speicherbetrieb`, `Betriebsart` `WW Ladung`), and which
states mean "charging" would be guesswork; `3WUV HZ/WW` on the older heat pumps has no options.

Not covered by the boiler rules:

- **R1-2, R3, R21** (boiler controllers): no burner on/off signal, only `HG Status`, whose
  states describe demand, not the flame. Flow, DHW setpoint and HG25 resolve.
- **BWS-1, BWL-1, BWW-1** (older heat pumps): abbreviated names (`T_Vorlauf`, `T_Rücklauf`,
  `3WUV HZ/WW`) and only a state list (`Status Wärmepumpe`); heat pumps are refused anyway.
- Modules (BM, BM-2, MM, KM, SM1/2, …), ventilation (CWL, CWL-2), WRS controllers (Modbus,
  not supported) and the CHP module: no heat generator. Their parameters may still match
  single roles (MM has a flow temperature and charging pumps), which is harmless because the
  boiler rules run only for boilers.

Where a rule's input is missing, the rule stays silent (e.g. no condensing share on COB-2).
Expert-only parameters are polled, not pushed, so on CGG-3 and FGB the burner runs are only as
precise as the poll interval.

The coverage tables are asserted by `crates/wism-analysis/tests/roles_catalog.rs` against the
committed `data/catalog.json` (`WISM_CATALOG=…` checks another catalog).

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
- The bridge does not call `Roles::with_dhw_controller` yet, so the A07 rules cannot speak
  until it does. With several BM-2 (one per heating circuit) the one that controls the DHW
  has to be chosen; the analysis crate does not know the bus topology.
- The DHW hygiene rules assume a storage when its temperature sensor reports values. On
  CGB-2 and FGB the WOLF data removes the storage temperature in combi configurations, but
  the bridge does not evaluate remove conditions yet (see above).
- Heat pumps get the hygiene rules with the same thresholds as boilers. Their DHW is often
  set to 45–50 °C for efficiency, so expect `dhw_temperature_low` and `anti_legionella_off`
  more often there; the findings stay information with the `hygiene` notice.
- MM and KM charge a storage only in some configurations (their DHW parameters have remove
  conditions). Until the bridge evaluates remove conditions, a module whose storage
  parameters are removed must give no samples (`NoDhwSamples`), or it would be judged on
  whatever the gateway answers.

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

The rows from short cycling to frequent DHW charges are the `boiler` group (boilers only), the
DHW temperature and anti-legionella rows the `dhw_hygiene` group (any device with a DHW
storage, heat pumps included; see [Roles](#roles-from-wolf-parameters-to-check-inputs)).
Oversized at part load, heating curve and summer/winter are not implemented yet.

| Finding | Condition (defaults) | Recommendation |
|---|---|---|
| Short cycling | median run < 10 min or > 3 starts per burner hour in heating mode | lower the heating curve first, raise HG09 (cycle lock) only if the off periods are bound by it, lower HG04 (max heating output) if mostly at minimum modulation, check HG60/HG01/HG33 hysteresis |
| Oversized at part load | > 80 % of heating burner time at HG02 minimum and short runs | lower HG04 and raise HG09 as for short cycling; report the structural oversizing (HG02 is never recommended, see Tier X) |
| Poor condensing | condensing share in heating mode < 70 % | lower heating curve / MI02 TV-max, check pump (HG16/HG17, HG37/HG38), hydraulic balancing |
| Spread too small | spread < 5 °C at > 50 % modulation; **skipped for HG40 = 02, 11 or 12** (the boiler pump feeds mixers, a hydraulic separator or a plate exchanger, so the boiler spread reflects the primary loop) | pump too strong: lower HG17, or switch HG37 to spread control ("Spreizung") with HG38 = 15–20 °C |
| DHW overheating boiler | boiler overtemperature during charges > HG25 + 3 °C (HG25 = boiler overtemperature over the DHW setpoint during charging, default 15 °C) | overtemperature not explained by the setting: check the sensor and HG22 |
| Boiler overtemperature during charges (optimisation) | HG25 ≥ 15 °C and median charge duration < 30 min | info: HG25 = 10 °C gives a lower return and flue-gas temperature at the cost of longer charges; never below about 8 °C |
| Frequent DHW charges | > 4 charges/day with short duration | increase HG15 (storage hysteresis) |
| DHW temperature low (`dhw_temperature_low`, warning, WW-01) | storage temperature never ≥ 50 °C in the window, or DHW setpoint < 50 °C | hygiene: DHW ≥ 50 °C, better 60 °C, or the anti-legionella function (A07) |
| DHW temperature high (`dhw_temperature_high`, warning, WW-01, Tier X) | DHW setpoint > 65 °C | report only: scalding and scale (BM-2: do not set above 65 °C) |
| Anti-legionella off (`anti_legionella_off`, info, WW-02) | A07 = `Aus` and DHW setpoint < 60 °C | information: A07 weekly at a time with little draw (A23, e.g. Sunday 14:00); the household needs to know the time (scalding) |
| Anti-legionella cannot reach 65 °C (`anti_legionella_hg23`, warning, WW-02/OT-07) | A07 on and HG23 < 65 °C | the function heats to 65 °C only with HG23 ≥ 65 °C: raise HG23 to 65 °C (installer) |
| Anti-legionella without effect (`anti_legionella_not_reached`, warning, WW-02) | A07 on throughout the last 7 days, storage temperature known throughout, and never ≥ 60 °C for 60 min in a row | the function did not complete (BM-2: it holds 65 °C until the storage was at 60 °C for an hour): check HG23, the A07/A23 time, the DHW time programme and the sensor (installer) |
| Heating curve too high | mixer flow regularly at TV-max or rooms above setpoint (Home Assistant only) | lower the curve in 2–3 °C steps: Temperaturanpassung −1 (user level), or flow temperature at design outdoor temperature −3 °C; lower the base temperature if too warm in all weather, the design-point flow temperature if too warm only in cold weather |
| Summer/winter threshold | burner heats on days with mean outdoor temp above the summer switch | check summer/winter changeover and ECO/ABS |

DHW hygiene details (`rules::dhw_hygiene`):

- **Storage only.** The rules speak only when the storage temperature (`dhw_temp`) is known
  for at least 3 days of the window; what heats the storage does not matter. A combi boiler
  has no storage temperature in the WOLF data, and its setpoint is an outlet temperature,
  which W 551 and A07 are not about.
- **The setpoint is the one the storage is charged to**: the median over the DHW charges of
  the highest setpoint during each charge, from at least 3 charges and 3 days of setpoint
  data. The effective setpoint drops outside the DHW time programme and rises to 65 °C during
  the anti-legionella run; neither moves the median. Without charges the setpoint rules stay
  silent and only the measured temperature counts.
- The A07 state is the one in force at the end of the window. `anti_legionella_not_reached`
  needs the function on and the temperature known for the whole last week, so it is silent
  in the first week after the bridge starts and right after A07 is switched on.
- Boundaries: exactly 50 °C, 60 °C and HG23 = 65 °C are fine; 60 min at ≥ 60 °C is enough.
- The building type is not known: for multi-family or commercial systems (tank > 400 l or
  > 3 l in a pipe run) DVGW W 551 requires 60 °C at the outlet, and the Trinkwasserverordnung
  requires Legionella testing when the water is supplied commercially or publicly. The
  findings do not cover these; `Notice::Hygiene` tells the user that they take precedence.

The BM-2 heating curve is defined by four points, not by a slope: base temperature
(Sockeltemperatur, default 20 °C), curve start point (default 18 °C outdoor), design outdoor
temperature (default −16 °C) and the flow temperature at the design outdoor temperature
(default 55 °C direct circuit, 35 °C mixer circuit). Temperaturanpassung (−4…+4) shifts the
curve in parallel by (design flow − base temperature)/10 per step. Recommendations name these
points; a "slope" only exists on the old BM module.

HG38 is the flow/return spread setpoint and is only used when HG37 (pump control type) is set
to spread control ("Spreizung"). Its default is 15 °C on CGB-2-14/20/24 and 20 °C on
CGB-2-38/55.

Every rule has: id, group, inputs, window, minimum data (e.g. ≥ 3 days, ≥ 10 burner starts),
severity (info/warning), the evidence numbers, the recommendation tier, the parameter(s)
concerned with their current value and allowed range from the WOLF data, and its notices.

## Notices

Every `Finding` carries `notices: Vec<Notice>`, a typed list that clients translate by
`Notice::key()`; `Display` gives the English text. The list always starts with
`no_warranty`.

| Key | On | English text |
|---|---|---|
| `no_warranty` | every finding | Information only, without warranty. It does not replace a qualified heating installer; you change settings at your own risk. |
| `hygiene` | DHW hygiene findings | Drinking-water hygiene rules for your building (e.g. DVGW W 551, the Trinkwasserverordnung for rented or large systems) and your installer take precedence. |
| `scalding` | findings that suggest or report DHW at 60 °C and above, and the anti-legionella function (65 °C) | Water at 60 °C and above scalds within seconds. Tell everyone in the household when the water is this hot. |

Rendering:

- **MQTT**: the finding JSON carries the keys, e.g.
  `{"id": "anti_legionella_off", "severity": "info", "evidence": {"dhw_setpoint": 55.0},
  "parameters": ["A07", "A23"], "notices": ["no_warranty", "hygiene", "scalding"]}`.
  Consumers without translations show the English texts above.
- **Home Assistant**: the keys are translation keys of the integration
  (`issues.<finding id>` for the finding, `notices.<key>` for the notes). A repair issue
  shows the finding first and the notices below it, `no_warranty` last as a footer; the
  "Heating check" sensor lists the keys in its attributes. Notices are never left out to
  save space.

## Recommendation tiers

- **Tier U (user):** BM-2 user-level settings (Temperaturanpassung, Sparfaktor, summer/winter
  changeover, ECO/ABS, DHW setpoint, time programmes).
- **Tier F (installer level, low risk):** reversible comfort or efficiency parameters (HG01,
  HG04, HG09, HG15, HG16/17/37/38, HG25, HG33, HG60, MI03, A07, A12, and HG23 only up to
  65 °C so that A07 works). The finding always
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
  - hygiene: a DHW setpoint above 65 °C (scalding; reported by `dhw_temperature_high`) or
    below 50 °C (below 60 °C in large systems); disabling A07 (anti-legionella) when the
    DHW setpoint is below 60 °C; thermal disinfection at 70 °C; switching off circulation
    in large systems
  - hydraulics: TRV presettings, hydraulic balancing, pump replacement, water fill or
    treatment (VDI 2035); these are installer recommendations
  - structural changes ("replace boiler", "add buffer"): information only
- **Tier H (drinking-water hygiene, information):** since 2026-12-03 the check gives
  legionella-related findings (`dhw_temperature_low`, `anti_legionella_off`,
  `anti_legionella_hg23`, `anti_legionella_not_reached`). They are phrased as information
  (raise the DHW setpoint to at least 50 °C, better 60 °C; enable A07 weekly; HG23 ≥ 65 °C)
  and always carry the `hygiene` notice: local regulations and the installer take
  precedence, and there is no warranty. They never recommend lowering a temperature.

## Configuration

Recommendations can be switched off: the check as a whole, single rules by id, and everything
below a minimum severity. `wism_analysis::check::Config` holds this; the default runs every
rule from severity `info` on. Rules that are off give no findings, and a rule group without an
active rule is not computed. `check::run(&config, &roles, window, &samples)` returns a `Report`
with the findings and the rule groups that were skipped on the device, with their reason.

Rule ids (stable; `rules::RULES`):

| Group | Id | Severity |
|---|---|---|
| `boiler` | `short_cycling`, `poor_condensing`, `spread_too_small`, `dhw_overheating`, `frequent_dhw_charges` | warning |
| `boiler` | `hg25_optimisation` | info |
| `dhw_hygiene` | `dhw_temperature_low`, `dhw_temperature_high`, `anti_legionella_hg23`, `anti_legionella_not_reached` | warning |
| `dhw_hygiene` | `anti_legionella_off` | info |

Skip reasons (`Unsupported::key`): `heat_pump`, `no_burner_signal`, `no_burner_samples`,
`no_dhw_temperature`, `no_dhw_samples`.

### MQTT bridge (planned)

| Variable | Default | |
|---|---|---|
| `WISM_HEATING_CHECK` | `on` | `on`/`off` (also `true`/`false`, `yes`/`no`, `1`/`0`) |
| `WISM_HEATING_CHECK_DISABLED_RULES` | empty | rule ids separated by commas, e.g. `anti_legionella_off,hg25_optimisation` |
| `WISM_HEATING_CHECK_MIN_SEVERITY` | `info` | `info` or `warning` |

`Config::parse` reads exactly this text form (case and spaces do not matter); a malformed
value stops the bridge at startup. Unknown rule ids are kept and logged as a warning
(`Config::unknown_rules`), so a configuration survives a renamed rule.

The bridge also offers a **"Heating check" switch** in Home Assistant, so the check can be
turned off in the UI:

- `wism/analysis/enabled`: `1`/`0`, retained. `WISM_HEATING_CHECK` sets it at the first
  start; afterwards the retained state wins, so a change in Home Assistant survives restarts.
- `wism/analysis/enabled/set`: `1`/`0`. The **only command that wism accepts retained**: it
  changes nothing on the heating, so a replayed message is harmless. Every other `/set` stays
  non-retained only (see [mqtt.md](mqtt.md)).

### Home Assistant integration (planned)

The options flow offers the same settings: heating check on/off, the rules to switch off (a
multi-select of the rule ids, translated names) and the minimum severity. Changing them
re-runs the check; issues and entities of rules that are now off are removed.

## Output

Per analysed device (`<device>` as in [mqtt.md](mqtt.md)); with the check off nothing is
published and the entities are unavailable, never "0 findings".

**MQTT bridge (planned):**

| Topic | Payload | Retained |
|---|---|---|
| `wism/analysis/<device>/findings` | JSON: `{"findings": [...], "skipped": [{"group": "boiler", "reason": "heat_pump"}]}`; each finding as in [Notices](#notices) | yes |
| `wism/analysis/<device>/<rule id>` | `1` while the rule has a finding, else `0`; cleared when its group is skipped | yes |
| `wism/analysis/<device>/<kpi>` | key figures | yes |

Discovered entities (on the device, `entity_category: diagnostic`, available while the bridge
is online and the check is on):

- **"Heating check"** `sensor`: state = number of open findings; attributes `findings` (with
  evidence, parameters and notice keys), `notices` (the English texts of the keys used) and
  `skipped`.
- One **`binary_sensor`** per active rule (`device_class: problem`), so users can build their
  own notifications with automations. Rules that are off have no entity.
- The "Heating check" `switch` (above), on the bridge device.

**Home Assistant integration (planned):**

- Each finding becomes a **Repairs issue**: `ir.async_create_issue(hass, DOMAIN,
  f"{device}_{rule_id}", is_fixable=False, is_persistent=False, severity=…,
  translation_key=rule_id, translation_placeholders=…)` with the evidence, the parameters
  and the notices in the description (finding first, `no_warranty` last). Repairs has no
  info level: `warning` and `info` findings both map to `IssueSeverity.WARNING`, and the
  description states the finding's own severity. The issue is deleted
  (`ir.async_delete_issue`) when the finding goes away, its rule is switched off or the check
  is turned off. Users can **Ignore** single issues in the Repairs UI.
- No persistent notifications: Home Assistant discourages them for integrations; Repairs is
  the place for this.
- The same entities as the bridge, all `diagnostic`: the "Heating check" sensor (enabled by
  default) and one `binary_sensor` (`problem`) per active rule (disabled by default).

## Testing

Rules are pure functions over time series. Tests feed recorded or synthetic series and
assert the findings (`crates/wism-analysis/tests/`).
