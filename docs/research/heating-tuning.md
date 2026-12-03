# Heating tuning: rule catalogue for the wism heating check (WOLF CGB-2 / MM / BM-2)

> **What this is:** a sourced rule catalogue (KPIs, thresholds, recommended parameter
> changes and what never to recommend) that feeds [`../heating-check.md`](../heating-check.md).
> Written as part of the research that analysed the official WOLF Smartset PC software 4.0.7
> and live traces of a reference installation; the rules themselves are based on WOLF
> manuals and the literature cited below. Date: 2026-12-03.
>
> German quotes from manuals and sources are given in English translation. WOLF parameter
> and state names are kept in German where they are identifiers (as shown on the device and
> in the data files), with an English gloss. Source titles are kept in their original language.

**How to read this report**

- **[S]** marks a sourced fact. The link next to it is the source.
- **[J]** marks my own engineering judgement. Use these as configurable defaults, not as facts.
- **[F]** marks forum or field reports. They are secondary evidence: plausible practice, not norms.
- WOLF parameter defaults are taken verbatim from the manuals actually read for this report:
  - CGB-2-14/20/24, Montage- und Wartungsanleitung (installation and maintenance manual) 3063421_201512 ([CGB-2 manual][cgb2]).
  - CGB-2-38/55, Betriebsanleitung für die Fachkraft (installer operating manual) 8616183_202405 ([CGB-2-38/55][cgb2big]).
  - BM-2 Betriebsanleitung für die Fachkraft (installer operating manual) 3063305_202311 ([BM-2][bm2]).
  - Mischermodul MM (mixer module) 3061590_201910 ([MM][mm]).

  Other firmware or editions may differ. **Always read the current value and range from the device**; never hard-code them.

---

## 0. Cross-cutting conventions

### 0.1 Which WOLF parameters are involved (CGB-2-14/20/24 unless noted) [S] ([CGB-2 manual][cgb2], table p. 36)

| Param | Meaning (WOLF name) | Default 14/20/24 kW | Range | Notes |
|---|---|---|---|---|
| HG01 | burner switching hysteresis, start value of the dynamic hysteresis (Schalthysterese Brenner) | 12 K | 7–30 | 38/55 kW: 15 K ([CGB-2-38/55][cgb2big]) |
| HG02 | minimum burner output (untere Brennerleistung) | 26/24/24 % | 1–100 | manual: "may only be changed by qualified personnel" |
| HG03 | maximum burner output, DHW (obere Brennerleistung WW) | 100 % | –100 | DHW only |
| HG04 | maximum burner output, heating (obere Brennerleistung HZ) | 100/88/88 % | –100 | also applies to cascade, building management (GLT) and chimney sweep mode (**Kaminkehrer**) |
| HG07 | heating pump overrun time (Nachlaufzeit Heizkreispumpe) | 1 min | 0–30 | 38/55 kW: 3 min |
| HG08 | maximum boiler temperature, heating, TV-max (Kesselmaximaltemperatur HZ) | 75 °C | 40–90 | not active during DHW charging |
| HG09 | burner cycle lock, heating mode only (Brennertaktsperre) | 7 min | 1–30 | reset by power cycle or reset button |
| HG12 | gas type (Gasart) | Nat. Gas | Nat./LPG | gas valve must be adapted too, so this is gas-side |
| HG15 | storage (DHW tank) hysteresis (Speicherhysterese) | 5 K | 1–30 | |
| HG16 / HG17 | heating pump output min / max (Pumpenleistung HK) | 45 % / 70 % | 15–100 | 38/55 kW: 45 / 90 % |
| HG19 | storage charging pump overrun, summer (Nachlauf Speicherladepumpe) | 3 min | 1–10 | in winter a fixed 30 s |
| HG20 | maximum storage charging time (max. Speicherladezeit) | 120 min | Off (Aus)/30–180 | exceeding it gives FC 52 |
| HG21 / HG22 | boiler min / max temperature (Kessel min / max) | 20 / 85 °C | 20–90 / 50–90 | |
| HG23 | maximum DHW temperature (WW-Maximaltemperatur) | 65 °C | 50–90 | anti-legionella heats to 65 °C only if HG23 ≥ 65 |
| HG25 | boiler overtemperature during storage charging (Kesselübertemperatur bei Speicherladung) | 15 K | 1–30 | 38/55 kW: range 0–40 |
| HG33 | burner hysteresis run time (Laufzeit Brennerhysterese) | 10 min | 1–30 | |
| HG37 | pump control type (Typ Pumpenregelung) | Linear | fixed value (Festwert) / Linear / spread (Spreizung) | |
| HG38 | flow/return spread setpoint for ΔT pump control (Soll-Spreizung) | 15 K | 0–40 | 38/55 kW: 20 K |
| HG39 | soft start time (Zeit Softstart) | 3 min | 0–10 | |
| HG40 | system configuration (Anlagenkonfiguration) | 01 | 01/02/11/12/51/52/60 | |
| HG60 | minimum switching hysteresis (minimale Schalthysterese) | 7 K | 2–30 | 38/55 kW: 1–30 |
| HG62 | system correction factor for energy accounting (Anlagen-Korrekturfaktor) | – | – | 38/55 manual; calibrates the computed gas use against the gas bill |

### 0.2 Mixer module MM [S] ([MM][mm], pp. 31–35)

| Param | Meaning (WOLF name) | Default | Range |
|---|---|---|---|
| MI01 | minimum mixer circuit temperature (min. Mischerkreistemperatur) | 0 °C | 0–80 °C |
| MI02 | maximum mixer circuit temperature (max. Mischerkreistemperatur) | 50 °C | 20–80 °C |
| MI03 | heating-curve offset, boiler setpoint above mixer setpoint (Heizkurvenabstand) | 10 K | 0–30 K |
| MI04 | screed drying / functional heating (Estrichtrocknung / Funktionsheizen) | 0 | 0–3 |

- Manual: MI02 "does not replace the maximum thermostat for switching off the pump" (translated).
- Consistency requirements stated by WOLF:
  - **HG08 ≥ MI02 + MI03 + HG01**
  - **HG22 ≥ HG08**
  - for DHW charging via the MM: HG08 ≥ DHW setpoint + MI17 + HG01

### 0.3 BM-2 settings [S] ([BM-2][bm2], ch. 10, 12, 14)

- **The BM-2 heating curve is not defined by a slope ("Steilheit").** It is defined by four points:
  - base temperature (Sockeltemperatur): default 20 °C
  - curve start point (Startpunkt Heizkurve): default 18 °C outdoor
  - design outdoor temperature, NAT (Normaußentemperatur): default −16 °C
  - flow temperature at the design outdoor temperature, Tv_NAT (Vorlauftemperatur bei Normaußentemperatur): default 55 °C for the direct circuit, 35 °C for the mixer circuit
- The old BM module used a slope (Steilheit) of 0–3.0, with defaults 1.2 for the direct circuit and 0.8 for the mixer circuit ([old BM manual via manualslib][bmold]).
- Temperature adjustment (Temperaturanpassung) −4…+4 shifts the curve in parallel by **(Tv_NAT − Sockel)/10 K per step**. With the defaults that is (55 − 20)/10 = 3.5 K per step.
- Saving factor (Sparfaktor) 0…10 lowers the flow by the same per-step amount, but only during setback phases.
  - The default is given as 4 in §10.2.1 and as 2 in the §14 examples. The manual contradicts itself, so read the value from the device.
- Winter/summer changeover (Winter/Sommer-Umschaltung): default 20 °C, range 0–40.
- ECO/ABS (setback-to-standby threshold): default 10 °C, range −10…40.
- A04 (outdoor temperature averaging, Außentemperatur-Mittelung): default 3 h, range 0–24 h.
- A07 (anti-legionella function, Antilegionellenfunktion): default off (Aus); options Mon…Sun or daily (täglich).
- A08 (maintenance message, Wartungsmeldung): default off (Aus); options operation-dependent (betriebsabhängig, shown after 10–15 months) or date-dependent (datumsabhängig).
- A09 (frost protection limit, Frostschutzgrenze): default 2 °C.
- A12 (setback stop, Absenkstopp): default −16 °C.
- A13 (minimum DHW temperature, WW-Min): default 45 °C.

### 0.4 Recommendation tiers (to embed in every finding) [J]

Even the manual says HG parameter changes "may only be carried out by an approved specialist company" (translated) [S] ([CGB-2 manual][cgb2], p. 36). wism should therefore attach a tier to every finding:

- **Tier U (user):** BM-2 user-level settings. These are Temperaturanpassung (temperature adjustment), Sparfaktor (saving factor), winter/summer changeover, ECO/ABS, DHW setpoint and time programmes. Phrase the finding as "you can change …".
- **Tier F (Fachmann = installer level, low risk):** reversible comfort or efficiency parameters behind the installer access code. These are HG01, HG04, HG09, HG15, HG16/17/37/38, HG25, HG33, HG60, MI03, A07 and A12. Phrase the finding as "discuss with your installer / change if you know what you are doing". Always show the old value, the proposed value and the rollback value.
- **Tier X (never recommend a change; only report):** see §7.

### 0.5 Data hygiene applied to every rule [J]

- **Exclude these periods from the heating KPIs:**
  - DHW mode (Betriebsart = WW-Betrieb / Kombibetrieb, i.e. DHW / combined operation)
  - chimney sweep mode ("Kaminkehrer": the device runs at full output)
  - frost protection
  - "100% kali" (flue calibration)
  - screed drying (Estrichtrocknung, MI04 ≠ 0)
  - fault (Störung)
  - the first 10 minutes after a power-on
  - data gaps longer than 2× the poll interval
- **Window and minimum data:**
  - 7-day rolling window
  - at least 3 days of data and at least 10 heating burner starts
  - report KPIs **per outdoor-temperature band**: ≤ 0 °C, 0–8 °C and 8–15 °C (averaged outdoor temperature). Some cycling in mild weather is physically unavoidable (see TAKT-01).
- **Burner start detection:** an off→on transition of the burner status (Brennerstatus "Ein" = on), or of "Zünden" (ignition) if available. When a counter exists, prefer its delta over the window, and flag the counter as implausible if it disagrees with the transitions by more than 20 % [J].
- **Each finding carries:** the evidence numbers, the window, the threshold, the current parameter value and range read from the device, the tier and the rollback value.

---

## 1. Cycling ("Takten")

### TAKT-01: Short cycling in heating mode

**Detects:** too many burner starts for the heat delivered.

**Signals:** burner status, operating mode (Betriebsart), outdoor (averaged), counters if present.

**Computation:** for heating-mode runs only, per outdoor band:

- `starts_per_burner_hour = starts / burner_hours`
- `run_median`, `run_p10` (minutes per run)
- `starts_per_day`
- `off_median` (minutes between stop and next start)

**Thresholds (defaults):**

| Level | median run | starts per burner hour | Sources |
|---|---|---|---|
| good | ≥ 20 min | ≤ 1 | "very minimum cycle … at least 10 minutes but 20 minutes or more is better" [S, vendor] ([Velocity Boiler Works][velocity]); ≤ 1 start per burner hour regarded as good [F] ([HTD][htd-starts], [Viessmann community][vicomm]) |
| info | 10–20 min | 1–3 | 2–3 starts per burner hour "probably unavoidable in the transitional season" (translated) from about 10 °C outdoor [F] ([Viessmann community][vicomm]); 1–3 = "light cycling" (translated) [F] ([hausmodernisierung-ratgeber][hmr]) |
| warning | < 10 min | > 3 | > 3 = "heavy cycling" (translated) [F] ([hmr]) |
| severe | < 5 min | > 6 | > 6 = "very heavy cycling, device possibly too large" (translated) [F] ([hmr]); runs of 1–5 min = short cycling [S, vendor] ([W.C. Rouse][rouse]) |

- **Only escalate to warning or severe if the condition holds in the ≤ 8 °C band.** In the 8–15 °C band, emit info only [J].
- **Caution:** an older IKZ text called 6–10 starts per operating hour normal ([IKZ][ikz2003]). Practitioners reject this ("absolute horror", [HTD][htd-starts]). Do not use it.

**Why it matters [S]:**

- UK government lab tests (KIWA, 24 kW condensing boiler) measured efficiency at constant loads:
  - at 30 % minimum modulation and 55 °C return, efficiency was 86.3 % at a 5.26 kWh demand
  - it fell to 77.5 %, 71.4 % and 62.2 % as demand dropped below the minimum output, where the boiler cycles
  - at 10 % minimum modulation, efficiency stayed at about 87 % down to about 4 kWh

  ([DESNZ HEM-VAL-05][hem], Annex A).
- The Wolff et al. field study of 60 condensing boilers found that units sized for DHW demand are too large for heat loads of 25–50 W/m² and operate "largely below the burner's modulation range, in cycling mode" (translated). The **mean boiler load was β = 0.09** (1.8 kW for a 20 kW boiler) ([Wolff/Teuber/Budde/Jagnow, IfHK][wolff]).

**Cause classifier (deterministic, evaluated per run) [J]:**

1. **Load below minimum output:** modulation sits at the HG02 floor (within +5 %-points) for more than 70 % of the run, and the run ends by the hysteresis being reached. Indicates oversizing; go to TAKT-02.
2. **Overshoot or too little hysteresis:** the run ends while modulation is still above HG02 + 10 %-points. The boiler never had time to modulate down. Suspect HG01, HG33 or HG60 too small, soft start too long, or a high pump speed driving a fast return-temperature rise.
3. **Flow-limited:** the run ends with boiler temperature at HG08 or HG22, or near the TW limit (FC 06 = 102 °C), with a flow/return spread above 25 K. Suspect low flow: TRVs closed, pump minimum too low, air or dirt. Go to OT-03.
4. **External on/off:** HG13 = "RT" (room thermostat on E1), or BM-2 room shutdown A11 active. The cycling is room-thermostat driven.
5. **Cycle-lock-bound:** `off_median` ≈ HG09 (within ±1 min) for more than 60 % of off periods. The lock is the effective limiter, so raising HG09 will lengthen the cycles. If `off_median` ≫ HG09, raising HG09 has no effect; do not recommend it.

**Recommended actions (Tier F, in this order):**

| Step | Parameter | Change | Basis |
|---|---|---|---|
| a | heating curve | lower first (BW-02). A lower flow setpoint gives more off-time headroom per kWh and a lower return | [S] Wolff: heating curves set too high are a main field defect ([wolff]) |
| b | HG09 Taktsperre | 7 → 15–20 min, max 30; only if cause 5 applies | [S] function and range ([cgb2]); [F] 30 min gave about 12 starts/day on a CGB-2-20 ([heizungsforum CGB-2-20][hf-cgb20]); installer set 30 min on a CGB-2-38/55 ([hf-3855][hf-3855]) |
| c | HG01 / HG33 / HG60 (dynamic hysteresis) | HG01 12 → 15–20 K; HG33 10 → 15–20 min; HG60 7 → 8–10 K. Only for cause 2 | [S] "the higher … the … longer the burner run time" (translated); the dynamic reduction HG01→HG60 over HG33 exists "to avoid short burner run times" (translated) ([cgb2] pp. 37, 43) |
| d | HG04 max heating output | lower towards the building's design heat load ÷ nominal output (typically 40–60 % on oversized units) when causes 1 or 2 dominate | [S] function ([cgb2]); [F] reduced cycling in practice ([hf-cgb20]); the effect is mainly less overshoot at start. HG04 **does not** lower the minimum output, so it cannot fix cause 1 by itself [J] |
| e | HG39 Softstart | info only: 3 min default; shorter = faster modulation-up | [S] ([cgb2]); [F] ([hf-cgb20]) |
| f | pump (HG16/HG17/HG37) | see BW-03; high pump speed gives a warmer return and earlier shutdown | [S] Wolff: oversized integrated pumps → small spread, high return, "increased switching frequency" (translated) ([wolff]) |

**Caveats:**

- Longer HG09 and larger HG01:
  - allow bigger flow-temperature swings, up to setpoint + HG01
  - can make comfort worse in radiator systems with small water content
  - **in underfloor heating without a mixer, a larger HG01 can push the flow above the screed limit.** Require MI02 or a safety thermostat check.
- HG09 is reset by a power cycle [S].
- Lower HG04:
  - may be insufficient on the design day or after setback recovery (setback needs 30–50 % extra power, [S] [energieverbraucher][ev-nacht])
  - must be validated against the energy signature (OT-06)
  - when the chimney sweep measures, HG04 must be at factory value. The 38/55 manual instructs resetting HG04 for the chimney sweep function [S] ([cgb2big] §6).
- **Never touch HG02** (Tier X).

**Confidence:** medium. Thresholds come from a vendor guide plus consistent practitioner consensus; there is no norm. The efficiency mechanism is strongly sourced (UK lab data, German field study).

### TAKT-02: Oversized at part load

**Detects:** the boiler cannot modulate down to the actual heat demand.

**Signals:** modulation, burner status, HG02, HG04, nominal output (model), energy signature (OT-06).

**Computation:**

- `share_at_min` = heating burner time with modulation ≤ HG02 + 5 %-points, divided by heating burner time
- `mean_mod` = mean modulation while running
- `P_min_kW` = minimum output from the model table:

  | CGB-2 model | 14 | 20 | 24 |
  |---|---|---|---|
  | min output at 80/60, natural gas [S] ([cgb2] p. 8) | 1.8 kW | 3.8 kW | 4.8 kW |
  | min output at 50/30 | 2.1 kW | 4.4 kW | 5.6 kW |

- `P_design` = design heat load from OT-06

**Thresholds:**

- `share_at_min > 80 %` and TAKT-01 ≥ warning gives a warning (default from the concept) [J].
- **Sizing check:** proKlima criterion "the output delivered at the lower modulation limit [must] be smaller than half the building heat load" (translated). For heat loads < 6 kW a lower limit of up to 3 kW is allowed. The alternative criterion is a water content of at least 1 l/kW [S] ([haustec/proKlima][haustec]).
- Flag `P_min_kW > 0.5 · P_design` as "structurally oversized" [S-based].

**Action:**

- Tier F: HG04 as in TAKT-01 d, plus HG09 as in TAKT-01 b.
- Explain that the structural fix needs an installer: more water volume or buffer, or a smaller unit. This is out of scope for parameters.
- Field data: German boilers are oversized by a factor of about 1.8 on average, and calculated heat loads were about 30 % above the measured ones [S] (Jagnow/Wolff, summarised in [Verbrauchsanalyse][jw-va], [Wikipedia Heizlast][wiki-heizlast]).

**Caveats:**

- Do not recommend raising HG02 to "force longer runs". It removes modulation range.
- Do not recommend lowering HG02. That is gas-side, flame-stability territory (Tier X).

**Confidence:** high on the mechanism, medium on the 80 % threshold.

---

## 2. Condensing efficiency

### BW-01: Poor condensing (return temperature vs. dew point)

**Signals:** return temperature (Rücklauftemperatur), burner status, operating mode (Betriebsart), modulation, HG12 (gas type).

**Computation (heating mode only; DHW charging excluded and reported separately):**

- `cond_share` = burner time with T_return < T_dew, divided by burner time. Weight by modulation if available [J].
- Burner-time-weighted `T_return_mean`.
- Graded bins: ≤ 40 °C, 40–45, 45–50, 50–T_dew, > T_dew.

**Dew point defaults:**

- **Natural gas: 55 °C** (configurable 52–57).
  - [S] "Only with return temperatures below 57 °C can the condensation heat be used" (translated) ([haustec][haustec])
  - [S] about 57 °C for natural gas ([SBZ][sbz]); 56 °C ([Vaillant][vaillant-tp])
  - [S] with about 30 % excess air (≈ 9 % CO2), typical for gas condensing boilers, the dew point is about 130 °F ≈ 54 °C ([Gas Master][gasmaster])
  - 55 °C is a sensible middle value [J]
- **LPG / propane (HG12 = LPG): 52 °C** [J].
  - [S] Vaillant lists propane 53 °C ([vaillant-tp]).
  - Some sources list "LPG (Flüssiggas) 57 °C", which contradicts the lower hydrogen content of propane. I assume this is an error [J].

**Thresholds:**

- `cond_share < 70 %` in heating mode gives a warning (concept default) [J].
- Additional info if `T_return_mean > 45 °C` while outdoor > 0 °C [J].
- Rationale [S]:
  - In the same lab rig, the boiler reached **95.3 % at 35 °C return vs. about 86–88 % at 55 °C return** ([HEM-VAL-05][hem]).
  - BRE uses an efficiency change of **0.28 %/K of return temperature** for gas boilers (as summarised from [BRE SAP 2009 note][bre], not read in full).
  - Field efficiencies in the UK were well below rated values: mean 82.5 % for combis ([EST in-situ 2009][est]).

**Action:** see BW-02 (curve), BW-03 (pump/spread), BW-05 (mixer offset) and BW-06 (balancing). Choose the action from the co-findings.

**Caveats:**

- Return temperature is measured inside the boiler. In systems with a hydraulic separator or overflow valve (HG40 = 11/12, or a bypass), the boiler return can be warmer than the system return. Wolff names minimum-flow devices as a cause of "return temperature increase" (Rücklauftemperaturanhebung) [S] ([wolff]).
- The condensing share is a proxy. Condensing starts gradually below the dew point and is substantial only well below it [J].

**Confidence:** high (physics and multiple sources).

### BW-02: Heating curve too high

**Signals:**

- outdoor (averaged)
- flow setpoint and actual (direct circuit and mixer circuit)
- curve points (Sockel, Start, NAT, Tv_NAT, Temperaturanpassung)
- MI02
- optional room temperatures and TRV positions (Home Assistant)

**Computation:**

- (a) Reconstruct the curve and compute Tv at the current outdoor temperature.
- (b) `mixer_at_max_share` = time with mixer setpoint ≥ MI02 − 1 K.
- (c) With HA: `room_over` = room actual − room setpoint, averaged over heating hours.
- (d) Design check: Tv_NAT vs. emitter type.

**Thresholds:**

- With HA: rooms above setpoint by ≥ 1 K for ≥ 50 % of heating hours while the curve is active [J].
- Tv_NAT > 55 °C for radiators, or > 35–40 °C for a mixer/underfloor circuit, gives info "check design". The BM-2 factory design points are 55 °C (HK) and 35 °C (MK) [S] ([bm2] §14).
- Mixer at MI02 for > 20 % of heating time gives info "MI02 or curve limits" [J].
- The legal context asks for exactly this:
  - The German building energy law demands, for systems in buildings with ≥ 6 units, "lowering the flow temperature or optimising the heating curve in case of gross misadjustment" (translated) [S] ([GEG §60b][geg60b]). gesetze-im-internet labels the page "GModG" as of 2026-12-03.
  - Wolff found curves set too high as a typical field defect [S] ([wolff]).

**Recommended procedure (Tier U for Temperaturanpassung; Tier F for the curve points):**

1. Open all TRVs fully (setting 5) in the main rooms and suspend setback during the test. [S] VZ (consumer advice centre): flow "as low as possible … so that the rooms are still warm enough with the thermostatic valves fully open, usually setting 5" (translated) ([Verbraucherzentrale][vz-opt]).
2. Lower the flow by **2–3 K per step**: Temperaturanpassung (temperature adjustment) −1, or Tv_NAT −3 K. [S] Viessmann procedure, reported by inFranken ([inFranken][infranken]).
3. Wait **≥ 24 h with radiators and ≥ 48 h with underfloor heating**. [S] ([inFranken][infranken], [Bosch/Buderus community docs][bbwp]); [S] co2online suggests 1–2 days of logging per step ([co2online][co2-fbh]).
4. Stop when the first room just fails to reach its setpoint, then go one step back up. [S] ([bbwp]).
5. If too warm in all weather, lower the level (Sockel or Temperaturanpassung). If too warm only in cold weather, lower Tv_NAT, i.e. the slope. [S] (co2portal via search; [J] mapping to BM-2 points).

**Caveats:**

- A mild October day says nothing about January. Validate in the ≤ 0 °C band before closing the finding [J].
- Underfloor heating: never raise MI02 (screed).
- Do not recommend if rooms are already below setpoint.
- One room with a much higher demand indicates a balancing problem (BW-06), not a curve problem [J].

**Confidence:** high for the procedure; medium for the HA-based detection thresholds.

### BW-03: Flow/return spread too small (pump too strong)

**Signals:** flow, return, modulation, HG37, HG38, HG16, HG17, HG40.

**Computation:** median (flow − return) over heating-mode samples with modulation > 50 % and a burner run longer than 5 min (steady state).

**Thresholds:**

- Spread < 5 K gives a warning; 5–10 K gives info (concept default) [J].
- Target 15–20 K for radiator systems with condensing boilers:
  - [S] the WOLF default ΔT setpoint is 15 K (14–24 kW) or 20 K (38/55 kW) ([cgb2], [cgb2big])
  - [S] Zukunft Altbau: condensing boilers need a low return, i.e. a high spread ([Zukunft Altbau][zukunftaltbau])

**Action (Tier F):**

- Switch HG37 to "Spreizung" (spread control) with HG38 = 15–20 K, keeping HG16 as the floor.
- Or, with Linear, lower HG17 by 10 %-points per step.
- [S] Wolff: integrated boiler pumps have "far too high delivery pressures" (translated); together with unbalanced networks this gives "small temperature spreads, increased return temperatures and increased switching frequency" (translated) ([wolff]).
- [S] Field data: boilers with *controlled* pumps were about 2.5 %-points worse, presumably because those pumps were more oversized ([wolff]).

**Caveats:**

- **Skip this rule for HG40 = 02, 11 or 12** (pump acts as feeder to mixers, separator or plate exchanger). The boiler spread then reflects the primary loop [J].
- Too little flow causes overheat lockouts (FC 06 at > 102 °C, FC 02 at ≥ 108 °C) [S] ([cgb2] p. 64). After any pump reduction, monitor OT-03 for 7 days.
- Pumping harder is a bad fix for cold rooms: more electricity, noise and heat use [S] ([VZ Abgleich][vz-abgleich]).

**Confidence:** medium-high.

### BW-04: Spread too large / flow too low

**Detects:** under-supply.

**Thresholds [J]:**

- steady-state spread > 25 K at modulation < 50 %, or
- flow temperature rises above setpoint + HG01 within 2 minutes of a start, or
- any FC 06 event.

**Action:**

- Info: check that TRVs are not all closed, check pump minimum (HG16 ↑ 5–10 %-points), venting and dirt filter.
- Installer if it recurs.

**Confidence:** medium (judgement-based thresholds, sourced failure mode).

### BW-05: Mixer circuit: boiler overtemperature above mixer demand (MI03)

**Signals:** boiler setpoint and actual, mixer setpoint and actual, MI03, HG40, MI02, HG08, HG22, HG01.

**Computation:**

- `boiler_over_mixer` = boiler setpoint − max(mixer setpoints) during pure heating (no DHW).
- `mixer_tracking_error` = mixer actual − mixer setpoint.
- Consistency checks below.

**Thresholds:**

- Info if HG40 = 02 (mixer circuits only), MI03 ≥ 10 K, **and** mixer tracking error stays within ±2 K for 95 % of the time. Suggest MI03 = 5–7 K [J].
- **Consistency checks** [S] ([mm] p. 31):
  - HG08 < MI02 + MI03 + HG01 gives a warning ("mixer circuit cannot reach its setpoint")
  - HG22 < HG08 gives a warning

**Action (Tier F):**

- Lower MI03 in 2 K steps.
- Re-check the mixer tracking error after 48 h.
- Roll back if the mixer runs fully open and below setpoint.

**Caveats:**

- MI03 exists so that the mixer can regulate without lagging (R3/MM manuals). With a direct circuit or a DHW tank on the same boiler, the boiler temperature is set by the highest demand anyway, so MI03 matters less [J].
- MI02 is not a safety device; underfloor heating needs its own maximum thermostat [S] ([mm]).

**Confidence:** low-medium. The effect is sound physics, but no source quantifies a good MI03 value.

### BW-06: Hydraulic balancing indicator (report only)

**Signals:** spread (BW-03), room temperatures (HA), curve height, cycling.

**Detects [J]:** some rooms persistently below setpoint while others are above, **plus** a small spread **plus** a high curve. This is the classic unbalanced-network signature.

**Action:** recommend a hydraulic balancing by an installer, using method B with a room-by-room heat-load calculation.

**Why [S]:**

- For buildings with ≥ 6 units, balancing to "Verfahren B" (VdZ/ZVSHK) is legally required after a heating installation. It must include a room-by-room heat load per DIN EN 12831-1, a check of the emitters, and adjustment of the flow-temperature control ([GEG §60c][geg60c]).
- OPTIMUS (balancing + pump + curve) saved about 8–10 kWh/(m²·a) on average ([OPTIMUS report][optimus], [delta-q][optimus-dq]).
- Only < 10 % of the systems studied in OPTIMUS were balanced [S].
- Balancing without adapting pump and curve loses much of its effect [S, secondary].

**Never:** recommend the user to change TRV presettings automatically.

**Confidence:** detection low-medium; recommendation high.

---

## 3. Domestic hot water (DHW, storage tank via 3-way valve)

### WW-01: DHW setpoint sanity

**Signals:** DHW setpoint and actual, A07, HG23, building type (configured: single/two-family vs. multi-unit), storage volume (configured).

**Thresholds:**

| Setpoint | Finding | Source |
|---|---|---|
| < 50 °C | warning (hygiene) | [S] W 551 small systems: "temperatures < 50 °C should be avoided" (translated); outlet > 60 °C must be *possible* ([Dimplex W 551 summary][dimplex551]) |
| 50–57 °C | info (OK for single/two-family homes with daily use; suggest A07 weekly) | [S] Single/two-family homes count as small systems regardless of tank size; W 551 is a recommendation there ([dimplex551]). [S] The WOLF manual itself: 50 °C is the lower acceptable value, legionella risk "practically excluded" (translated) with daily use, tank ≤ 400 l and full exchange within 3 days ([cgb2] p. 15) |
| 58–65 °C | ok | [S] UBA: ≥ 60 °C at the heater outlet, ≥ 55 °C everywhere in the pipework ([UBA][uba-ww]) |
| > 65 °C | warning (scalding, scale) | [S] BM-2: "Do not set the hot water temperature above 65 °C" (translated) ([bm2] §12.2.5) |

**Additional checks:**

- Water hardness ≥ 15 °dH (configured): WOLF recommends ≤ 50 °C against scaling [S] ([cgb2] p. 15). This conflicts with the hygiene recommendations. Report both and let the user decide, with A07 as the compromise [J].
- **Large systems** (multi-family or commercial; tank > 400 l or > 3 l per pipe run): 60 °C at the outlet is mandatory, the circulation return must be ≥ 55 °C (drop < 5 K), and the tank must be heated fully once a day [S] ([dimplex551]). Never recommend lowering DHW below 60 °C there.
- **Legionella testing** (Trinkwasserverordnung 2023 §31): the operator must test for Legionella when the water is supplied as part of a commercial or public activity (e.g. rented flats) and the system has a storage or central flow heater of more than 400 l, or more than 3 l in a pipe between the heater outlet and a tap (circulation not counted), has showers or other facilities that create water mist, and is not in a one- or two-family house. Commercial supply only: at least every three years; otherwise at least yearly [S] ([trinkwv31]). wism cannot know any of this, so DHW findings say that these rules take precedence.

**Confidence:** high.

### WW-02: Anti-legionella function (A07/A23)

**Computation:**

- If A07 = Aus and DHW setpoint < 60 °C: info, suggest A07 = weekly at an A23 time with low draw (e.g. Sunday 14:00) [J].
- Verify effectiveness: after an ALF trigger, DHW actual ≥ 60 °C must be held for ≥ 60 min within the same day. Otherwise warning.
- WOLF logic: ALF sets the setpoint to 65 °C until the actual has been ≥ 60 °C for one continuous hour. The circulation pump runs during ALF. If an external source (solar) held ≥ 65 °C for 1 h, ALF is skipped that day [S] ([bm2] §12.2.5).
- Requires HG23 ≥ 65 °C [S] ([cgb2] HG23). If HG23 < 65 and A07 ≠ Aus: warning "ALF cannot reach 65 °C".

**Caveats:**

- Scalding risk during ALF; the user must be informed of the time [S] ([bm2]).
- 70 °C thermal disinfection is a different, installer-only measure [S] ([dimplex551]). Never recommend it automatically.

**Confidence:** high.

### WW-03: Boiler overtemperature during charging (HG25)

**Signals:** boiler flow during DHW operation (WW-Betrieb), DHW setpoint, HG25, HG22, charge duration.

**Computation:** `charge_over` = median(boiler flow − DHW setpoint) in the second half of each charge.

**Expected value [S]:** about HG25 (default 15 K), capped by HG22 ([cgb2] HG25: purpose "short charging times", translated).

**Fix to the concept's rule:**

- **"boiler > DHW setpoint + 12 K" would fire on every factory-set device.**
- Instead, flag:
  - (a) `charge_over > HG25 + 3 K`: the overtemperature is not explained by the setting; check the sensor or HG22 [J].
  - (b) Optimisation info if HG25 ≥ 15 K **and** median charge duration < 30 min: suggest HG25 = 10 K. A lower boiler temperature during charging gives a lower return, a lower flue-gas temperature and fewer losses, at the cost of longer charges [J].

**Caveats:**

- With HG25 too low, charges get long, heating is paused longer (DHW priority), and at > HG20 (120 min) FC 52 follows [S] ([cgb2] HG20).
- Do not go below about 8 K [J].

**Confidence:** medium (sourced mechanism, judgement on the value).

### WW-04: Frequent short DHW charges (HG15)

**Computation:**

- `charges_per_day`
- `charge_duration_median`
- night charges with no draw. Draw is inferred: DHW actual falls slowly, < 1 K/h, vs. a step drop [J].

**Thresholds [J]:**

- `> 4 charges/day` with median < 15 min gives info (concept default).
- Night charges ≥ 1 per night on ≥ 5 of 7 nights gives info "standby or circulation losses".

**Action (Tier F):**

- HG15: 5 → 8–10 K. Charging starts at setpoint − HG15 [S] (example in [cgb2]: 60 °C setpoint, 5 K hysteresis → start at 55 °C).
- Constraint: setpoint − HG15 ≥ 45 °C. If the setpoint is < 60, combine with A07 [J].
- If night charges dominate, check the circulation (WW-05) and tank insulation.

**Confidence:** medium-low (judgement thresholds).

### WW-05: Circulation pump timing

**Signals:** HG14 (A1 output function: Zirk100 / Zirk50 / Zirk20 / Zirkomat, i.e. circulation pump modes), circulation time programme (BM-2), night charges (WW-04).

**Finding:** HG14 = Zirk100 **without** a BM-2 time programme gives info. The pump then runs continuously; "without an accessory controller, output A1 is permanently activated" (translated) [S] ([cgb2] HG14).

**Suggestions:**

- A time programme covering the draw periods.
- Or Zirk50 (5 min on / 5 off) or Zirk20 (2 on / 8 off), or Zirkomat (push button, 5 min) [S] ([cgb2]).

**Sources and limits:**

- [S] UBA: use time control to switch the circulation pump off for some hours, observing hygiene: ≥ 60 °C, no stagnation ([UBA][uba-ww]).
- [S] The law lists "optimising circulation operation" (translated) under health-protection rules as a measure ([GEG §60b][geg60b]).
- The "max 8 h off per day" figure is a DVGW W 551 requirement for **large systems**. I only found it in secondary sources, so it is unverified here.
- For single/two-family homes there is a residual risk when switching off [S] ([Stiftung Warentest][test-leg]).

**Never:** recommend switching off circulation in large systems, or below 60 °C storage.

**Confidence:** medium.

### WW-06: Long charges / FC 52

- **Detects:** charge duration > 60 min (info [J]), or FC 52 (max charge time HG20 exceeded) [S].
- **Possible causes [S]** ([cgb2] HG20): device too small, scaled tank or coil, permanent draw.
- **Action:** maintenance / descaling by an installer (report only).

---

## 4. Seasonal operation, setback

### SW-01: Summer/winter changeover too high

**Signals:** averaged outdoor (A04 window), W/S setting, heating burner time per day.

**Computation:**

- `heating_days_above` = days with averaged outdoor > 15 °C and heating burner time > 0.
- Building heating-limit temperature from the energy-signature intercept (OT-06).

**Thresholds:**

- W/S setting ≥ 18 °C gives info "BM-2 default 20 °C is high" [S] ([bm2] §10.2.2 default 20 °C).
- [S] Verbraucherzentrale (consumer advice centre): "In most houses the heating limit temperature need not be set higher than 15 degrees Celsius" (translated) ([VZ][vz-opt]).
- [S] VDI 3807 degree days use a 15 °C heating limit ([DWD][dwd-gtz]).
- [S, secondary] Typical heating limits:

  | Building | Heating limit |
  |---|---|
  | unrenovated old building | 15–17 °C |
  | after GEG | 12–14 °C |
  | low-energy house | 11–14 °C |
  | passive house | 9–11 °C |

  ([hausbauberater][hausbau-hgt], [42watt/co2online][42watt]).
- [S] Lowering the heating limit is an optimisation measure named in [GEG §60b][geg60b].

**Action (Tier U):**

- Set W/S to max(15 °C, signature intercept + 1 K) [J].
- Keep A04 at 3–24 h. A longer window avoids flip-flopping in spring and autumn [J].

**Caveats:**

- DHW still runs in summer.
- Bathrooms and other rooms with higher setpoints may want later switch-off.
- Comfort first: recommend, never enforce.

**Confidence:** medium-high.

### SW-02: ECO/ABS

- **Fact [S]:** in setback phases, if averaged outdoor > ECO/ABS (default 10 °C), the circuit goes to standby instead of reduced operation ([bm2] §10.2.3).
- **Info [J]:** for radiator houses, ECO/ABS = 10–12 °C is reasonable. For underfloor heating, ECO/ABS standby can cause morning under-temperature; consider ECO/ABS ≤ 8 °C or Sparfaktor 0–2.
- **Confidence:** medium-low (judgement).

### SW-03: Night setback / Sparfaktor vs. emitter type

**Signals:** time programme (setback phases), Sparfaktor, emitter type (configured per circuit: radiator / underfloor), recovery burner behaviour.

**Facts [S]:**

- Each Sparfaktor step lowers the flow by (Tv_NAT − Sockel)/10 K ([bm2] §14.1.5).
- Setback in a single-family home saves 5–12 % vs. continuous heating ([VZ Energieberatung][vz-nacht]).
- For underfloor heating or heat pumps, strong setback "brings … little, lowers … comfort, and usually even harms efficiency" (translated) ([VZ][vz-opt]).
- Setback recovery needs 30–50 % more power ([energieverbraucher][ev-nacht]).

**Findings [J]:**

- (a) Underfloor circuit with Sparfaktor ≥ 4: info, suggest 0–2.
- (b) Recovery after setback causes ≥ 3 starts in the first hour, or more than 1 h at HG04 maximum, with HG04 reduced (TAKT-01 d): info, conflict between HG04 limitation and setback. Smaller Sparfaktor or an earlier start.
- (c) **A12 Absenkstopp (setback stop) < −12 °C gives a warning.** The CGB-2 manual: "cancel the night setback at outdoor temperatures (below −12 °C)" (translated), because of increased ice formation at the flue terminal with risk of injury or damage [S] ([cgb2] p. 36). The BM-2 default of −16 °C is below this. Recommend A12 = −12 °C (Tier F).

**Confidence:** high for (c), medium for (a), low for (b).

### SW-04: Frost protection (report only)

- A09 default 2 °C. Below it, the heating pump runs permanently [S] ([bm2] §12.2.7).
- Never recommend lowering it.

---

## 5. Other deterministic checks

### OT-01: Flue-gas temperature

**Signals:** flue-gas temperature (Abgastemperatur), return, modulation.

**Computation:**

- `dT_flue` = flue − return, per modulation bin (≤ 30 %, 30–60 %, > 60 %).
- Monthly baseline per bin; trend vs. baseline at comparable return temperature (±3 K).

**Reference values [S]:**

| CGB-2 model | 14 | 20 | 24 |
|---|---|---|---|
| flue temp at Qmax, 80/60 → 50/30 | 62 → 45 °C | 70 → 50 °C | 76 → 50 °C |
| flue temp at Qmin | 25–33 °C | 25–33 °C | 25–33 °C |

([cgb2] p. 8). Safety trip at > 110 °C (FC 07). The sensor sits in the condensate pan [S] ([cgb2] p. 64).

**Thresholds:**

- `dT_flue > 30 K` gives a warning "check / clean the heat exchanger". [S] The Remeha manual uses exactly this criterion ([Remeha Gas 210 ECO][remeha]).
- Normal is about 5 K above return at part load and about 15 K at full load [S/F] ([remeha], HTD measurement report).
- Rising trend > 10 K vs. baseline in the same bin gives info "maintenance" [J]. [S] A rising flue temperature vs. the last measurement indicates a fouled exchanger ([SHK Profi][shkprofi]).

**Confidence:** medium. The Remeha threshold transfers to WOLF by analogy only.

### OT-02: System pressure

**Signals:** system pressure (Anlagendruck), boiler temperature.

**Thresholds [S]** ([cgb2] pp. 49, 62, 64):

- < 0.8 bar gives a warning (device warns)
- < 0.5 bar: burner stops
- FC 107 if no ≥ 150 mbar rise at pump start
- fill to about 2 bar; commissioning target 2.0–2.5 bar
- safety valve 3 bar
- expansion vessel pre-pressure 0.75–0.95 bar

**Findings [J]:**

- (a) Pressure < 1.2 bar cold gives info "top up soon".
- (b) Loss > 0.2 bar per 30 days (temperature-normalised: compare at the same boiler temperature ±5 K) gives a warning "leak or expansion vessel; installer".
- (c) Cold-to-hot swing > 0.6 bar, or hot pressure > 2.7 bar, gives a warning "expansion vessel pre-pressure or volume; installer".

**Caveat:** topping up is a user action per the manual. Fill water quality (VDI 2035) is installer territory; mention it.

**Confidence:** sourced limits high; trend thresholds judgement.

### OT-03: Overheat / safety trips and error codes

**Signals:** fault code history.

**Mapping [S]** ([cgb2] pp. 64, 82–90):

| Code | Meaning |
|---|---|
| FC 01 | STB > 185 °C, lockout |
| FC 02 | TB ≥ 108 °C, lockout |
| FC 06 | TW > 102 °C, auto-reset |
| FC 07 | flue > 110 °C, lockout |
| FC 40 | flow monitoring: < 150 mbar rise |
| FC 41 | return > eSTB temperature |
| FC 52 | max DHW charge time |
| FC 107 | pressure too low |

**Rules [J]:**

- Any lockout code gives a warning "installer". Never recommend resetting repeatedly; FC 96 = "reset button pressed too often" (translated) [S].
- FC 06 ≥ 2 per week gives a warning "low flow / pump / TRVs", linked to BW-04 and HG07.

**Confidence:** high.

### OT-04: Maintenance due

- **Fact [S]:** annual inspection, with maintenance as needed, by an installer ([cgb2] p. 4). BM-2 A08 can generate a maintenance message after 10–15 months ([bm2] §12.2.6).
- **Rule [J]:**
  - Configured last-maintenance date older than 12 months gives info.
  - Older than 15 months gives a warning.
  - Suggest enabling A08.

### OT-05: Pump overrun (HG07)

- **Fact [S]:** default 1 min (14–24 kW) or 3 min (38/55 kW). It prevents a safety shutdown after the burner stops at high temperature ([cgb2], [cgb2big]).
- **Rule [J]:** boiler temperature rises > 5 K after burner off **and** pump stops within HG07, or FC 06 occurs right after a burner stop: info, suggest HG07 = 3–5 min.
- **Confidence:** low-medium.

### OT-06: Energy signature, heating degree days, heat-load estimate

**Signals:**

- daily gas energy, from the gas meter or WOLF energy accounting. On 38/55 calibrate with HG62 = bill ÷ computed [S] ([cgb2big] §7.2.38).
- daily mean outdoor (device sensor or DWD)
- DHW energy share (from DHW-mode burner time × mean modulation, or summer baseline)

**Computation:**

1. Daily space-heating power `P_d = (E_gas,d − E_DHW,d) / 24 h`, in kW. Multiply by an assumed seasonal efficiency of about 0.95 (configurable) to convert to heat [J].
2. Linear regression `P_d = H · (T_hl − T_out,d)` over days with T_out,d < 12 °C. Use robust regression, e.g. Theil-Sen [J].
   - [S] Jagnow/Wolff "Energieanalyse aus Verbrauch" (EAV): plot mean power against outdoor temperature. The slope H (kW/K) is the specific heat loss. The x-axis intercept is roughly the building's heating-limit temperature. Core heating months with mean outdoor < 6–8 °C scatter least ([Jagnow/Wolff Verbrauchsanalyse][jw-va], [Recknagel chapter][jw-reck]).
   - [J] daily data scatter more than monthly, so require ≥ 20 qualifying days and R² ≥ 0.7.
3. Design heat load:
   - `P_design = H · (20 °C − T_NAT)`, the conservative variant, or
   - the "effective" variant: extrapolate the regression line to T_NAT [S] ([jw-va], [Wikipedia Heizlast][wiki-heizlast]).
   - T_NAT comes from the BM-2 setting or DIN/TS 12831-1 for the location.
4. Degree-day normalisation:
   - `G20/15` = Σ(20 − T_out,d) over days with T_out,d < 15 °C [S] (VDI 3807, [DWD][dwd-gtz]).
   - `kWh per Kd` = E_heating / G20/15 over the same period. The long-term reference is the Würzburg 1961–90 value, 3883 Kd/a [S] ([Wikipedia Gradtagzahl][wiki-gtz]).

**Findings:**

| Finding | Condition | Source |
|---|---|---|
| (a) Oversizing | `P_min_kW > 0.5 · P_design` (links TAKT-02), and info if HG04 · P_nom > 1.3 · P_design. A 20–30 % margin on the calculated heat load suffices | [S] proKlima ([haustec]); margin: [S, secondary] (deutscheenergieaudit.de) |
| (b) Heating limit far below the W/S setting | links SW-01 | [J] |
| (c) Drift | weekly residual vs. model > +15 % for 2 consecutive weeks: "consumption above signature: check setting changes, faults, fouling" | [J] |
| (d) Mean boiler load | (heat delivered / (P_nom · hours)) in the heating season. Context: the field mean is β = 0.09 | [S] ([wolff]) |

**Caveats:**

- Solar and internal gains, fireplaces and occupancy changes distort the regression.
- Exclude holidays (BM-2 holiday mode).
- WOLF's computed gas consumption is modulation-based. Without HG62 calibration, absolute numbers are indicative only [S].

**Confidence:** method high (established literature); thresholds (c) judgement.

### OT-07: Parameter consistency (static, no time series needed)

[S] unless marked:

| Check | Severity | Source |
|---|---|---|
| HG08 ≥ MI02 + MI03 + HG01 | warning | [mm] |
| HG22 ≥ HG08 | warning | [mm] |
| HG23 ≥ 65 °C if A07 ≠ Aus | warning | [cgb2] |
| A12 ≥ −12 °C | warning | [cgb2] p. 36 |
| HG12 matches the dew-point config of BW-01 | info | [J] |
| HG04 back at factory after a chimney-sweep measurement, if the user documents one | info | [cgb2big] |
| HG13 / HG14 safety functions (Abgasklappe = flue damper, ext. Störung = external fault): report only | info | [cgb2] |
| W/S > ECO/ABS > A12 ordering plausible | info | [J] |

---

## 6. Heat pumps (later, notes only)

- The BM-2 maps the hysteresis to WP011 (default 2 K), max temperature to WP017 and min temperature to WP018 [S] ([bm2] §12.4.5). Cycling rules carry over with different thresholds. Heat pumps need a *small* spread (Zukunft Altbau: heat pumps want a low spread [S]).
- Setback is usually counter-productive for heat pumps [S] ([VZ][vz-opt]).
- GEG §60a (heat-pump operational check) applies; not researched in depth here.
- **Do not reuse BW-01 or BW-03 for heat pumps.**

---

## 7. Never recommend automatically (Tier X)

Report the value; do not propose a change.

1. **Gas-side and combustion:**
   - HG02 (min output; the manual: only by specialists)
   - HG12 (gas type: requires gas valve adaptation)
   - HG43 (IO base value / CO2)
   - HG44 (gas valve offset)
   - HG45 (flue length adaptation)
   - HG47/HG49 (CO2 setting)
   - any gas pressure or flue work

   ([cgb2], [cgb2big]).
2. **Safety functions:**
   - HG13/HG14 when set to Abgasklappe (flue damper), ext. Störung (external fault) or Fremdbelüftung (external ventilation)
   - HG10 (eBus address)
   - HG40 (system configuration)
   - raising HG08 or HG22
   - lowering A09 (frost protection)
   - resetting lockout faults
3. **Underfloor heating / screed:** raising MI02; starting or stopping MI04 Estrichtrocknung (screed drying) (must be agreed with the screed layer [S] [mm]).
4. **Hygiene:**
   - Since 2026-12-03 (owner decision) the WW-01/WW-02 hygiene findings are given as information, with a no-warranty and a hygiene notice; see [heating-check.md](../heating-check.md), Tier H. The items below stay report-only.
   - DHW > 65 °C or < 50 °C (never recommend setting either)
   - disabling A07 when the setpoint is < 60 °C
   - thermal disinfection at 70 °C
   - switching off circulation in large systems
5. **Hydraulics:** TRV presettings, hydraulic balancing, pump replacement, water fill or treatment (VDI 2035). Recommend an installer.
6. **Structural:** "replace boiler", "add buffer". Phrase as information, not as a recommendation to act.

Every Tier F recommendation must state:

- **one change at a time**
- an observation period: ≥ 7 days, or ≥ 2 days for curve steps
- the rollback value
- an automatic re-evaluation by the same rule. If the KPI did not improve by at least 20 %, suggest rollback [J].

---

## 8. Summary of default thresholds

| Rule | Default | Source quality |
|---|---|---|
| TAKT-01 | median run < 10 min or > 3 starts per burner hour (≤ 8 °C band) = warning; < 5 min or > 6 per hour = severe; ≥ 20 min = good | vendor + practitioner consensus |
| TAKT-02 | > 80 % burner time at HG02 floor; P_min > 0.5 · design heat load | proKlima criterion (S) |
| BW-01 | dew point 55 °C natural gas / 52 °C propane; condensing share < 70 % | S (dew point), J (70 %) |
| BW-02 | rooms ≥ 1 K over setpoint ≥ 50 % of heating hours; procedure 2–3 K steps, wait 24 h radiators / 48 h underfloor | S (procedure) |
| BW-03 | steady spread < 5 K at > 50 % modulation; target 15–20 K (HG38) | S (target), J (5 K) |
| BW-05 | HG08 ≥ MI02 + MI03 + HG01; MI03 10 → 5–7 K if the mixer tracks | S (constraint), J (value) |
| WW-01 | DHW < 50 warning, 50–57 info, 58–65 ok, > 65 warning | S |
| WW-02 | ALF must hold ≥ 60 °C for ≥ 60 min; HG23 ≥ 65 | S |
| WW-03 | charge overtemperature > HG25 + 3 K; suggest HG25 15 → 10 K if charges < 30 min | J (corrects the concept's +12 K) |
| WW-04 | > 4 charges/day, median < 15 min, then HG15 5 → 8–10 K | J |
| SW-01 | W/S ≥ 18 °C, then suggest max(15, signature intercept + 1) | S (15 °C) |
| SW-03 | A12 < −12 °C = warning; Sparfaktor ≥ 4 on an underfloor circuit = info | S / J |
| OT-01 | flue − return > 30 K = warning; +10 K trend = info | S (Remeha, analogous), J |
| OT-02 | < 0.8 bar warning; −0.2 bar per 30 days = leak; swing > 0.6 bar = expansion vessel | S (limits), J (trends) |
| OT-06 | regression on days < 12 °C, ≥ 20 days, R² ≥ 0.7; drift > 15 % for 2 weeks | S (method), J (thresholds) |

---

## Sources

- [cgb2]: WOLF, CGB-2(K)-14/20/24 Montage- und Wartungsanleitung, Art.-Nr. 3063421_201512. <https://www.farko.com/files/wolf_cgb-2_montageanleitung.pdf>
- [cgb2big]: WOLF, CGB-2-38/55 Betriebsanleitung für die Fachkraft, 8616183_202405. <https://www.immotecshop24.de/mediafiles/anleitung_prospekte/wolf/cgb-2-55-38-be.pdf>
- [bm2]: WOLF, BM-2 Betriebsanleitung für die Fachkraft, 3063305_202311. <https://static1.wolfeu.website.svc.wolf.eu/public/assets/editors/de-de/professionals/wissensmanagement/campus/seminarunterlagen/11-wrs-2/betriebsanleitung-bm-2_3063305_202311_web.pdf>
- [mm]: WOLF, Mischermodul MM Betriebsanleitung für die Fachkraft, 3061590_201910. <https://documents.unidomo.de/de/Installationsanleitung/Wolf/Wolf-w3061590-201910-Installationsanleitung.pdf>
- [bmold]: WOLF BM (old module), heating curve page, via manualslib. Content taken from a search snippet, not read in full. <https://www.manualslib.de/manual/115306/Wolf-Bm.html?page=24>
- [wolff]: Wolff, Teuber, Budde, Jagnow (IfHK, FH Braunschweig/Wolfenbüttel), "Betriebsverhalten von Heizungsanlagen mit Brennwertkesseln" (DBU AZ 14133), slides. <https://www.delta-q.de/wp-content/uploads/040621-Folien-FHWF.pdf>
- [hem]: UK DESNZ, HEM-VAL-05 "Lab testing – boiler cycling", Dec 2023 (KIWA lab data). <https://assets.publishing.service.gov.uk/media/65785a000467eb000d55f5ce/hem-val-05-lab-testing-boiler-cycling.pdf>
- [est]: Energy Saving Trust / Gastec, "In-situ monitoring of efficiencies of condensing boilers", final report 2009. <https://assets.publishing.service.gov.uk/media/5a75149be5274a3cb28697f7/In-situ_monitoring_of_condensing_boilers_final_report.pdf>
- [bre]: BRE, "Changes to the treatment of boilers in SAP 2009". Figure taken from a search summary. <https://bregroup.com/documents/d/bre-group/stp09-b01_changes_to_treatment_of_boilers_in_sap_2009>
- [haustec]: Leffers, "Gas-Brennwertsysteme: Nicht alle arbeiten energieeffizient" (proKlima criteria), haustec.de 2016/2017. <https://www.haustec.de/heizung/waermeerzeugung/gas-brennwertsysteme-nicht-alle-arbeiten-energieeffizient>
- [sbz]: SBZ, "Handwerkerfragen zur Brennwerttechnik". <https://www.sbz-online.de/heizung/technik-einbau-zukunftsperspektiven-handwerkerfragen-zur-brennwerttechnik>
- [vaillant-tp]: Vaillant AT, Lexikon "Taupunkt". <https://www.vaillant.at/privatanwender/tipps-und-wissen/lexikon-heizung-luftung-klima/taupunkt/>
- [gasmaster]: Gas Master, "The Tipping Point of High Turndown Ratios". <https://www.gasmaster.ca/articles/turndown-ratios/>
- [velocity]: Velocity Boiler Works, TS-1 Boiler Short Cycling. <https://www.velocityboilerworks.com/troubleshoot/phantom/ts-1/>
- [rouse]: W.C. Rouse, Boiler short cycling. <https://www.wcrouse.com/blog/boiler-short-cycling/>
- [hmr]: hausmodernisierung-ratgeber.de, "Gasheizung taktet". <https://hausmodernisierung-ratgeber.de/gasheizung-taktet/>
- [vicomm]: Viessmann Community, "Betriebsstunden zu Brennerstarts". <https://community.viessmann.de/t5/Gas/Betriebsstunden-zu-Brennerstarts/td-p/586529>
- [htd-starts]: HaustechnikDialog, "Starts / Betriebsstunden: was ist gut?" <https://www.haustechnikdialog.de/Forum/t/224754/Starts-Betriebsstunden-was-ist-gut-?PostSort=1>
- [ikz2003]: IKZ-Praxis, "Service und Wartung von Gas-Brennwertkesseln". <https://www.ikz.de/ikz-praxis-archiv/p0308/030810.php>
- [hf-cgb20]: heizungsforum.de, "Neue Wolf CGB-2-20 optimal einstellen". <https://www.heizungsforum.de/threads/neue-wolf-cgb-2-20-optimal-einstellen-heizkurve-etc.35112/page-3>
- [hf-3855]: heizungsforum.de, "MFH – CGB-2-38/55 – Häufige Taktsperre". <https://www.heizungsforum.de/threads/mfh-cgb-2-38-55-haeufige-taktsperre-seit-einbau.30986/>
- [dimplex551]: Dimplex Projektierungshandbuch, "DVGW-Arbeitsblatt W 551". <https://dimplex.atlassian.net/wiki/spaces/PRO/pages/3348332557/DVGW-Arbeitsblatt+W+551>
- [uba-ww]: Umweltbundesamt, "Warmwasser" (Umwelttipps). <https://www.umweltbundesamt.de/umwelttipps-fuer-den-alltag/heizen-bauen/warmwasser>
- [trinkwv31]: Trinkwasserverordnung (TrinkwV 2023) §31, Untersuchungspflichten in Bezug auf Legionella spec. <https://www.gesetze-im-internet.de/trinkwv_2023/__31.html>
- [test-leg]: Stiftung Warentest, "Legionellen: Energiesparen mit Infektionsgefahr?" <https://www.test.de/Legionellen-Energiesparen-mit-Infektionsgefahr-6185024-0/>
- [geg60b]: GEG §60b, Prüfung und Optimierung älterer Heizungsanlagen. <https://www.gesetze-im-internet.de/geg/__60b.html>
- [geg60c]: GEG §60c, Hydraulischer Abgleich. <https://www.gesetze-im-internet.de/geg/__60c.html>
- [vz-opt]: Verbraucherzentrale, "Heizung optimieren und Heizkosten sparen – so geht's". <https://www.verbraucherzentrale.de/wissen/energie/heizen-und-warmwasser/heizung-optimieren-und-heizkosten-sparen-so-gehts-30096>
- [vz-abgleich]: Verbraucherzentrale, "Hydraulischer Abgleich". <https://www.verbraucherzentrale.de/wissen/energie/heizen-und-warmwasser/hydraulischer-abgleich-so-wird-ihre-heizung-effizienter-30110>
- [vz-nacht]: Verbraucherzentrale Energieberatung, "Nachtabsenkung". <https://verbraucherzentrale-energieberatung.de/heizen/heizung-optimieren/nachtabsenkung/>
- [ev-nacht]: Bund der Energieverbraucher, "Nachtabsenkung". <https://www.energieverbraucher.de/de/nachtabsenkung__1838/>
- [infranken]: inFranken (Viessmann procedure for lowering the heating curve). <https://www.infranken.de/ratgeber/karriere-geld/waermepumpe-stromrechnung-vorlauftemperatur-heizkurve-hydraulischer-abgleich-nachtabsenkung-heizstab-dynamische-stromtarife-smart-meter-tmr-1-art-6412732>
- [bbwp]: Bosch/Buderus heat pump community docs, "Optimierungen". <https://bosch-buderus-wp.github.io/docs/optimierungen/>
- [co2-fbh]: co2online, "Fußbodenheizung einstellen". <https://www.co2online.de/modernisieren-und-bauen/heizung/fussbodenheizung/fussbodenheizung-einstellen/>
- [zukunftaltbau]: Zukunft Altbau, Praxisdialog Hydraulischer Abgleich 2023. <https://www.zukunftaltbau.de/fileadmin/user_upload/Veranstaltungen/Praxisdialoge/2023/Praxisdialog_Hydraulischer_Abgleich_30_03_2023_Donwloadfreigabe_ohne_Bilder.pdf>
- [optimus]: proKlima Hannover, OPTIMUS Abschlussbericht Teil 2. <https://www.proklima-hannover.de/infothek/studien-projekte/optimus/Abschlussbericht.Teil2_TechnischeOptimierungundEnergieeinsparung.pdf>
- [optimus-dq]: Wolff, OPTIMUS presentation (delta-q). <https://www.delta-q.de/wp-content/uploads/060127solvisforum.pdf>
- [remeha]: Remeha Gas 210 ECO installation manual (DE). <https://remehatools.be/wp-content/uploads/documents/archive/REMEHA/Gas/Gas%20210%20Eco/020501%20IM%20Gas%20210%20Eco%20DE.pdf>
- [shkprofi]: SHK Profi, "Wärmetauscher von Brennwertanlagen". <https://www.shk-profi.de/artikel/shk_Waermetauscher_von_Brennwertanlagen-3754937.html>
- [jw-va]: Wolff/Jagnow, "Verbrauchsanalyse Teil 1+2". <https://www.delta-q.de/wp-content/uploads/verbrauchsanalyse_teil_1u2_gekuerzt.pdf>
- [jw-reck]: Jagnow/Wolff, Recknagel chapter "Energiekennwerte". <https://www.delta-q.de/wp-content/uploads/Recknagel-Energiekennwerte.pdf>
- [wiki-heizlast]: Wikipedia, "Heizlast" (statistical heat-load method after Jagnow/Wolff). <https://de.wikipedia.org/wiki/Heizlast>
- [dwd-gtz]: DWD, description of monthly degree days according to VDI 3807. <https://opendata.dwd.de/climate_environment/CDC/derived_germany/techn/monthly/heating_degreedays/hdd_3807/historical/BESCHREIBUNG_derivgermany_techn_monthly_heating_degreedays_hdd_3807_historical_de.pdf>
- [wiki-gtz]: Wikipedia, "Gradtagzahl". <https://de.wikipedia.org/wiki/Gradtagzahl>
- [hausbau-hgt]: hausbauberater.de, "Heizgrenztemperatur". <https://www.hausbauberater.de/fachbegriffe/heizgrenztemperatur>
- [42watt]: 42watt, "Ab wann heizen" (citing co2online). <https://42watt.de/magazin/ab-wann-heizen>

[cgb2]: https://www.farko.com/files/wolf_cgb-2_montageanleitung.pdf
[cgb2big]: https://www.immotecshop24.de/mediafiles/anleitung_prospekte/wolf/cgb-2-55-38-be.pdf
[bm2]: https://static1.wolfeu.website.svc.wolf.eu/public/assets/editors/de-de/professionals/wissensmanagement/campus/seminarunterlagen/11-wrs-2/betriebsanleitung-bm-2_3063305_202311_web.pdf
[mm]: https://documents.unidomo.de/de/Installationsanleitung/Wolf/Wolf-w3061590-201910-Installationsanleitung.pdf
[bmold]: https://www.manualslib.de/manual/115306/Wolf-Bm.html?page=24
[wolff]: https://www.delta-q.de/wp-content/uploads/040621-Folien-FHWF.pdf
[hem]: https://assets.publishing.service.gov.uk/media/65785a000467eb000d55f5ce/hem-val-05-lab-testing-boiler-cycling.pdf
[est]: https://assets.publishing.service.gov.uk/media/5a75149be5274a3cb28697f7/In-situ_monitoring_of_condensing_boilers_final_report.pdf
[bre]: https://bregroup.com/documents/d/bre-group/stp09-b01_changes_to_treatment_of_boilers_in_sap_2009
[haustec]: https://www.haustec.de/heizung/waermeerzeugung/gas-brennwertsysteme-nicht-alle-arbeiten-energieeffizient
[sbz]: https://www.sbz-online.de/heizung/technik-einbau-zukunftsperspektiven-handwerkerfragen-zur-brennwerttechnik
[vaillant-tp]: https://www.vaillant.at/privatanwender/tipps-und-wissen/lexikon-heizung-luftung-klima/taupunkt/
[gasmaster]: https://www.gasmaster.ca/articles/turndown-ratios/
[velocity]: https://www.velocityboilerworks.com/troubleshoot/phantom/ts-1/
[rouse]: https://www.wcrouse.com/blog/boiler-short-cycling/
[hmr]: https://hausmodernisierung-ratgeber.de/gasheizung-taktet/
[vicomm]: https://community.viessmann.de/t5/Gas/Betriebsstunden-zu-Brennerstarts/td-p/586529
[htd-starts]: https://www.haustechnikdialog.de/Forum/t/224754/Starts-Betriebsstunden-was-ist-gut-?PostSort=1
[ikz2003]: https://www.ikz.de/ikz-praxis-archiv/p0308/030810.php
[hf-cgb20]: https://www.heizungsforum.de/threads/neue-wolf-cgb-2-20-optimal-einstellen-heizkurve-etc.35112/page-3
[hf-3855]: https://www.heizungsforum.de/threads/mfh-cgb-2-38-55-haeufige-taktsperre-seit-einbau.30986/
[dimplex551]: https://dimplex.atlassian.net/wiki/spaces/PRO/pages/3348332557/DVGW-Arbeitsblatt+W+551
[uba-ww]: https://www.umweltbundesamt.de/umwelttipps-fuer-den-alltag/heizen-bauen/warmwasser
[trinkwv31]: https://www.gesetze-im-internet.de/trinkwv_2023/__31.html
[test-leg]: https://www.test.de/Legionellen-Energiesparen-mit-Infektionsgefahr-6185024-0/
[geg60b]: https://www.gesetze-im-internet.de/geg/__60b.html
[geg60c]: https://www.gesetze-im-internet.de/geg/__60c.html
[vz-opt]: https://www.verbraucherzentrale.de/wissen/energie/heizen-und-warmwasser/heizung-optimieren-und-heizkosten-sparen-so-gehts-30096
[vz-abgleich]: https://www.verbraucherzentrale.de/wissen/energie/heizen-und-warmwasser/hydraulischer-abgleich-so-wird-ihre-heizung-effizienter-30110
[vz-nacht]: https://verbraucherzentrale-energieberatung.de/heizen/heizung-optimieren/nachtabsenkung/
[ev-nacht]: https://www.energieverbraucher.de/de/nachtabsenkung__1838/
[infranken]: https://www.infranken.de/ratgeber/karriere-geld/waermepumpe-stromrechnung-vorlauftemperatur-heizkurve-hydraulischer-abgleich-nachtabsenkung-heizstab-dynamische-stromtarife-smart-meter-tmr-1-art-6412732
[bbwp]: https://bosch-buderus-wp.github.io/docs/optimierungen/
[co2-fbh]: https://www.co2online.de/modernisieren-und-bauen/heizung/fussbodenheizung/fussbodenheizung-einstellen/
[zukunftaltbau]: https://www.zukunftaltbau.de/fileadmin/user_upload/Veranstaltungen/Praxisdialoge/2023/Praxisdialog_Hydraulischer_Abgleich_30_03_2023_Donwloadfreigabe_ohne_Bilder.pdf
[optimus]: https://www.proklima-hannover.de/infothek/studien-projekte/optimus/Abschlussbericht.Teil2_TechnischeOptimierungundEnergieeinsparung.pdf
[optimus-dq]: https://www.delta-q.de/wp-content/uploads/060127solvisforum.pdf
[remeha]: https://remehatools.be/wp-content/uploads/documents/archive/REMEHA/Gas/Gas%20210%20Eco/020501%20IM%20Gas%20210%20Eco%20DE.pdf
[shkprofi]: https://www.shk-profi.de/artikel/shk_Waermetauscher_von_Brennwertanlagen-3754937.html
[jw-va]: https://www.delta-q.de/wp-content/uploads/verbrauchsanalyse_teil_1u2_gekuerzt.pdf
[jw-reck]: https://www.delta-q.de/wp-content/uploads/Recknagel-Energiekennwerte.pdf
[wiki-heizlast]: https://de.wikipedia.org/wiki/Heizlast
[dwd-gtz]: https://opendata.dwd.de/climate_environment/CDC/derived_germany/techn/monthly/heating_degreedays/hdd_3807/historical/BESCHREIBUNG_derivgermany_techn_monthly_heating_degreedays_hdd_3807_historical_de.pdf
[wiki-gtz]: https://de.wikipedia.org/wiki/Gradtagzahl
[hausbau-hgt]: https://www.hausbauberater.de/fachbegriffe/heizgrenztemperatur
[42watt]: https://42watt.de/magazin/ab-wann-heizen
