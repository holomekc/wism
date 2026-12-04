# WOLF Smartset 4.0.7: data files and value converters, compared with legacy wism

> **What this is:** research notes on the official client's encrypted data files, the
> differences between its data and the older data shipped with legacy wism, and an exact
> specification of every value converter (decode/encode), plus the converter bugs found in
> legacy wism. Derived from analysing the official WOLF Smartset PC software 4.0.7
> (decompiled) and live traces of a reference installation. Date: 2026-12-03.

Paths used below:
- `CS/` = decompiled assembly `Wolf.SocketServer.ISMInterface`
- `SSB/` = decompiled assembly `LuCon.SocketServer.SocketServerBase`
- `CFG/` = decompiled assembly `LuCon.Common.ConfigService`
- `J/` = the legacy Java wism (`wolf-ism-seven-mqtt`), commit **3bc9938** (the version deployed at the reference installation; its converter/model/data files are byte-identical to older commits, only logging changed). Paths are relative to its main Java package.
- Data: the decrypted data files of the official client ("new data") and `src/main/resources/ism7/data/*.xml` of legacy wism ("wism data").

The research helper tools mentioned below (decryption script, data diff tools, test-vector generator) are not part of this repository.

Inferences are marked **(inferred)**. Everything else comes straight from the code or data.

---

## 1. How the .dat files are encrypted

- Loader: `lucon.common.secret/XmlSerialization.cs:15-21` → `Encryption.StreamHandlerDisposable(path, getStream, useEncryption)` → `Encryption.cs:CreateReaderStream(string,…)` (≈ line 66-82).
- The cipher is `Rijndael` with a 256-bit key (AES-256), CBC mode, PKCS7 padding (`Encryption.cs:CreateCryptoTransform`). Key and IV are **derived** with `Rfc2898DeriveBytes` (PBKDF2-HMAC-SHA1, 1000 iterations) from a static passphrase and a static salt, both embedded in the official client. The first 32 output bytes are the AES-256 key; the next 16 are the IV. The key material is deliberately not reproduced here.
  Note: the static `IV` array in the class is **not** used for the system-config files. It is only used by `DecryptString` and the stream-based overload.
- The research decryption script reads the key material at runtime from the decompiled `Encryption.cs`, so no key material is stored in the script either.
- Output: 9 XML files. Each is UTF-8 with a BOM and CRLF line endings: `converter, device, dictionary, fault_messages, gui, parameter, parameter_order, schema_view, sub_dialogs`.
- `schema_view`, `sub_dialogs` and `parameter_order` also ship as **encrypted .dat files in `system-config/`**. They are not embedded resources. Their loaders:
  - `CFG/SchemaViewTemplateServiceImpl.cs:32`
  - `CFG/DependentDefinitionTemplateServiceImpl.cs:29` (sub_dialogs)
  - `CFG/ParameterTemplateServiceImpl.cs:17,25` (parameter_order is loaded together with parameter.dat)

  `wwwroot/` holds only the web UI (JS/CSS).

## 2. New data compared with wism's data

**wism's data is clearly older.** It was committed in 2020 (`9f0f053`) and is a reformatted copy of an older app release. The new data is also a renumbered superset.

### ID scheme change
- DTID, PTID and CTID all moved from the "×1000" to the "×10000" scheme: `new = (old // 1000) * 10000 + old % 1000`. For example, DHK_BM 1000 → 10000 and PTID 1003 → 10003.
- This mapping matches 4648 of the old PTIDs. 4620 of them keep the same name; the other 28 were renamed.
- The app groups converters per device with `CTID / 10000 * 10000` (`CS/ConverterTemplateConfig.cs:86`).
- wism hard-codes `/1000*1000` in four places:
  - `J/model/data/converter/Converter.java:34`
  - `J/model/data/parameter/Parameter.java:70`
  - `J/db/DeviceDatabase.java:36`
  - `J/model/telegram/InfoNumberReadResponse.java:47`

  So **the new XML cannot be dropped into wism unchanged.**

### Counts

| file | new | wism |
|---|---|---|
| device templates | 48 | 40 |
| parameters | 5516 | 4661 |
| └ Numeric / Other / List / Text | 2858 / 1680 / 968 / 10 | 2412 / 1450 / 789 / 10 |
| converters | 5436 | 4600 |
| dictionary entries | 5071 (641 new DEU texts; new language column **POR**) | 4579 |
| fault messages | 440 (new attribute `faultMessageTemplateId`; 86 new (code, text) pairs) | 358 |
| gui ViewTemplates | 220 | 214 |
| schema_view templates | 29 | 26 |
| sub_dialogs (PTIDHierarchy / TimeProgramTemplate) | 51 / 25 | 42 / 22 |
| parameter_order | 5516 | 4661 |

Converter-type counts (new / wism):

| converter type | new | wism |
|---|---|---|
| NumericConverter16 | 2360 | 1892 |
| ModbusNumeric | 1423 | 1268 |
| ModbusCoilBit | 421 | 361 |
| Timeprog03F1 | 420 | 399 |
| ModbusHoldingBinaryRO | 338 | 312 |
| BinaryReadOnly | 174 | 146 |
| NumericConverter32 | 106 | 48 |
| ModbusRunDuration | 40 | 37 |
| Timeprog | 33 | 33 |
| BM2Time | 23 | 20 |
| SolarStatistic | 21 | 21 |
| BM2Date | 15 | 15 |
| ModbusKSUINTReg2 | 12 | 8 |
| Null | 10 | 10 |
| ModbusDate | 10 | 10 |
| ModbusOrderNumber | 8 | 4 |
| **TimespanConverterTemplate (new type, `TIMESPAN_DD_HH_MM`)** | **6** | 0 |
| Unicode | 4 | 4 |
| ModbusTime | 4 | 4 |
| DateTime | 2 | 2 |
| Mixer | 2 | 2 |
| READONLY_Bit0to3 | 2 | 2 |
| READONLY_Bit4to7 | 2 | 2 |

### Device templates
- **Added (8):**
  - 400000 RM-2
  - 410000 DHK_RM-2
  - 420000 WWSystem_RM-2
  - 430000 CGB-2-75100
  - 440000 TGB-2
  - 450000 DFB
  - 460000 FHA (176 params)
  - 710000 WRS-CKL Pool
- **Removed:** none.
- All 40 old templates are still there with the same name. Most gained parameters; the largest gains:

| device | params new | params wism |
|---|---|---|
| WRS-K | 1155 | 997 |
| CHA | 174 | 142 |
| CGB-2 | 97 | 79 |
| CGB-2-3855 | 93 | 75 |
| DHK_BM-2 | 72 | 60 |
| MK_BM-2 | 303 | 285 |
| WRS-HKVS | 407 | 371 |

- `ZirkSol_BM-2` now has `EnableEBus5InfoNumberTelegram=true` (it was false).
- A research diff tool (not published) gives the full list.

### Parameters and converters
- 868 parameters were added and 13 removed:
  - 30029 Frostschutzgrenze (frost protection limit)
  - 40064 Konstanttemperatur (constant temperature)
  - 50130 Puffertemperatur (Eingang 5/6, VF) (buffer temperature, input 5/6)
  - 660212 / 660327 (KG/WO)
  - 670059-670063 (Betriebsart, Freigabe KVS, Sollwert WRG/Heizen/Kühlen: operating mode, KVS release, setpoints for heat recovery/heating/cooling)
  - 680152-680154 (Verdichter Laufzeiten: compressor run times)
- Notable semantic changes (a research diff tool lists everything):
  - **CHA 270031-270034** (Eingang E1/E3/E4, Status TPW: inputs E1/E3/E4, TPW status): converter changed from `SS10` to `US`, and the descriptor changed from Numeric °C to a List `65088;Geöffnet;2000;Geschlossen` (open / closed).
  - 50114 (Tn Sammlertemperaturregelung Abschaltung: header temperature control, shutdown) changed from SS10 to US.
  - **390012 Zulufttemperatur (supply air temperature, CWL-2): TelegramNr changed 71 → 69.**
  - **660295/660296 (WRS-K EC-Motor Störung, EC motor fault): Modbus DatapointAddress changed 49/50 → 748/749.**
  - Enum lists got new values, for example:
    - Betriebsart (operating mode) 180142/200004/210010 gains `22;Durchfluss gering` (low flow)
    - 270050 gains `19;Pool`
    - 270068-73 gain `Pool`
    - 270039 value 4 renamed to "PV-Anhebung aktiv" (PV boost active)
    - CWL type 6 is now "CWL-T-300"
  - Max/min changes: 50024 max 15→16; 50051 min 10→7; 390023-30 now have device-specific minimums (40/75/100).
  - SolarStatistic `UnitName` "Wh;kWh(;MWh)" became "Wh". The app now returns Wh only, which matches the converter.
  - New dependency metadata fields: `IDependOnPTIDs`, `DependsOnMe…`, `ClientChooseCondition`, `BM0MasterDependentPTIDs`.
- `NumericConverter16Template` carries `ServiceReadNumber` (148×) and `ServiceWriteNumber` (115×). These are sent as `snr` on `in`/`iwr` (`SSB/TelegrBundleRequestFactory.cs:810-821`). **wism never sends `snr`** (see 4.11).
- `BusconfigProcessingType` appears 74×: Firmware, ProductionWeek/Year, SerialNumber. Two "Ersatzwert" (substitute value) checks apply:
  - Serial number: 0, 0x80008000 or 0xFFFFFFFF means "no value".
  - Week/year: 0, 255, 0x8000 or 0xFFFF means "no value".
  - Source: `SSB/BusconfigWriter.cs:407-427`.

## 3. Converter specification

### 3.0 Common rules
- **Bus bytes per infonumber are `[dh, dl]`, big-endian.**
  - Read: `InfonumberReadResponse.GetBytes()` puts `array[0]=DBHigh`, `array[1]=DBLow` (`CS/InfonumberReadResponse.cs`).
  - Write: `array[2i]` becomes dh and `array[2i+1]` becomes dl (`SSB/TelegrBundleRequestFactory.cs:345-353`).
  - Wire text format is `0x%02X`, uppercase (`CS/SpecialTelegramDataByteConverter.cs`).
- **Multi-telegram values** (`IMultiTelegramTemplate`): the byte array is the 2-byte values concatenated **in `TelegramNumbers` order** (`SSB/ResponseEntryJoinedTelegrams.cs:28-60`).
  - For list-typed templates (DateTime, SolarStatistic, Timespan, Timeprog, Unicode), `TelegramNumbers` is **sorted ascending** at load time (`CS/ConverterTemplateConfig.cs:151-154`). All 66 lists in the data are already sorted.
  - NumericConverter32 (`[High, Low]`) and Mixer (`[Open, Close]`) build a fresh, **unsorted** list on every call, so the XML order is the field order. Mixer 50001 has Open=2703 and Close=2702, so this matters.
  - A missing telegram is replaced by `00 00` and an error is logged (`ResponseEntryJoinedTelegrams.cs:35-39`).
- **Errors:** if any converter throws during decode, the parameter becomes `ParameterState.Error` with value `null` (`SSB/ParameterStore.cs:438-460`). A response state other than OK also gives `null`.
- **Write encoding never clamps or rounds to `StepWidth`, and never checks Min/Max.** The UI (Kendo NumericTextBox with `min`/`max`/`step`/`decimals` plus a "> max" message) enforces those on the client (`msi/wwwroot/js/app-all-20230405.min.js`) **(inferred: no server-side check found)**. A bridge must clamp and step-round itself.
- Descriptor `Decimals` is **display-only** and can differ from the converter's precision. 240 SS10/US10 parameters have `Decimals=0`, and 29 Modbus parameters have DecimalPlaces=1 with Decimals=0. The converter value (for example "21.5") is what the app sends **(inferred: the UI formats it to `Decimals`)**.

### 3.1 NumericConverter16Template (`CS/NumericConverter16Template.cs`)

**Decode** (`:91-136`):
1. If `isChar` and `b[0]==0x80`, the value is **null**. Otherwise `raw = b[0]`, read as sbyte if signed.
2. If not char and `b == 80 00`, the value is **null**.
3. Otherwise `raw = b0*256+b1`, read as `(short)` if signed.
4. The 0x8000 check runs **before** the signedness and type checks, so it also applies to **US, US10 and BOOL**. A real unsigned 32768 can never be shown.
5. BOOL: `raw>0` gives `"True"`, otherwise `"False"` (.NET `bool.ToString`). Note `0xFFFF` gives True.
6. Otherwise `Math.Round((decimal)raw / factor + offset, decimalPlaces, AwayFromZero)` and `ToString(InvariantCulture)`. Because this is `decimal`, there are **no trailing zeros**: 200/10 gives "20", not "20.0".

**Encode** (`:138-162`):
1. Parse with `decimal.Parse(v, InvariantCulture)` (NumberStyles.Number). This accepts whitespace, a sign and `,` as a thousands separator, so "21,5" becomes 215. It rejects exponents.
2. `raw = ToInt32(Round((v - offset) * factor, 0, AwayFromZero))`.
3. Write `[raw>>8 & 0xFF, raw & 0xFF]`, two's complement, silently truncated to 16 bits. Char types write `[raw & 0xFF, 0x00]`.
4. BOOL: `bool.Parse` ("true"/"false", case-insensitive; "1" throws) gives `[0x00, 0|1]`.

Type table (setters at `:169-277`, registration at `:279-298`):

| Type | factor | decimals | signed | char | notes |
|---|---|---|---|---|---|
| SS | 1 | 0 | yes | – | |
| SS10 | 10 | 1 | yes | – | |
| SS100 | 100 | 2 | yes | – | |
| US | 1 | 0 | **no** | – | 0x8000 is still null |
| US10 | 10 | 1 | no | – | |
| US4 | 4 | 0 | **yes** (`:265`) | – | value = raw/4 rounded to an integer |
| IntDiv60 / USM60 | 1/60 (`0.0166666666666666666666666667m`) | 0 | yes | – | display = raw×60; write = round(v/60) |
| SSPR | custom | 0 | no | – | decode `raw*20/51` (C# int division, truncates); encode `n=trunc(v); r=n*51/20; if (n*51%20>0) r++` (ceiling) — `:66-89` |
| BOOL | 1 | 0 | no | – | see above |
| SC / UC | 1 | 0 | yes / no | yes | not used in current data |

In use: US 1243, SS10 781, SS 137, US10 119, SS100 65, SSPR 9 (Brennerleistung %, burner output, **writable**), BOOL 3, IntDiv60 2 (Gebläsedrehzahl, fan speed, read-only), US4 1 (30024, writable).

### 3.2 NumericConverter32Template, UINT32 (`CS/NumericConverter32Template.cs:53-68`)
- Bytes: `[High.dh, High.dl, Low.dh, Low.dl]`, read as uint32 big-endian. Output is a decimal string.
- **No sentinel.** BusconfigWriter applies 0x80008000 only to serial numbers.
  - wism deviates: 0x80008000 (0x8000 in both telegrams) is "no value" for every UINT32 value.
    Devices report it for counters they do not keep (energy statistics of a CGB-2 without
    extended statistics); the app shows 2147516416. wism refuses to write it.
- Encode: `decimal.ToUInt32(decimal.Parse(v))` truncates fractions and throws on negatives.

### 3.3 BinaryReadOnlyConverterTemplate (`CS/BinaryReadOnlyConverterTemplate.cs:53-70`)
- `raw` is `b0*256+b1` for US/BIT, or `b0` for UC. **No sentinel.**
- With `Bitnumber`: `bit = (raw>>n)&1`, and the result is `"1"` if `bit == OnValue`, else `"0"`.
- Without Bitnumber: the result is `"1"` if `raw == OnValue`. OnValue defaults to 1.
- Read-only; encode throws NotImplemented. All 174 instances in the data have Type US and a Bitnumber.

### 3.4 MixerStateConverterTemplate (`CS/MixerStateConverterTemplate.cs:40-57`)
- Bytes: `[Open.dh, Open.dl, Close.dh, Close.dl]`.
- `Open.dl != 0` gives 2; else `Close.dl != 0` gives 1; else 0. Only the dl bytes are tested.
- The list `0;Aus;1;Zu;2;Auf` (off; closing; opening) therefore means **Open → 2 = "Auf"**. Read-only.

### 3.5 READONLY_Bit0to3 / Bit4to7 (`CS/READONLY_Bit0to3ConverterTemplate.cs:27-30`, `CS/READONLY_Bit4to7ConverterTemplate.cs:27-30`)
- `dl & 0x0F` and `(dl & 0xF0) >> 4` respectively. dh is ignored. Read-only.

### 3.6 BM2DateConverterTemplate (`CS/BM2DateConverterTemplate.cs:29-56`)
- One 16-bit word with packed bits: bits 15..9 = year-2000, bits 8..5 = month-1, bits 4..0 = day-1.
- `80 00` is null. Output is `dd.MM.yyyy`. An invalid date throws, which gives Error.
- Encode: `DateTime.Parse(v, de-DE)` → `(Y-2000)<<9 | (M-1)<<5 | (D-1)`. 2064-01-01 would collide with 0x8000.

### 3.7 BM2TimeConverterTemplate (`CS/BM2TimeConverterTemplate.cs:29-49`)
- dh = hour, dl = minute. `80 00` is null. Output is `HH:mm`; hour > 23 throws.
- Encode: `DateTime.Parse(de-DE)` → `[hour, minute]`.

### 3.8 DateTimeConverterTemplate (`CS/DateTimeConverterTemplate.cs:37-90`), 3 telegrams
- `Date_DD_MM_YY`: `[day][month][year-2000]` as 16-bit words, giving `dd.MM.yyyy`.
- `TIME_hh_mm_ss`: `[h][m][s]`, giving `HH:mm` (seconds are dropped). Writing sends s=0.
- No sentinel; invalid values throw.

### 3.9 SolarStatisticConverterTemplate (`CS/SolarStatisticConverterTemplate.cs:28-78`)
- Telegrams in ascending order: `[W][kW]` or `[W][kW][MW]`, each an unsigned 16-bit word.
- Value = `W + kW*1000 (+ MW*1e6)`, output as an integer string in Wh.
- **Sentinel: every word is 0xFFFF**, giving null. This is not 0x8000.
- Encode: `long.Parse`. Then:
  - `MW = n/1e6`
  - for the 3-telegram type, `n %= 1e6`
  - `kW = n/1000`, `W = n%1000`
  - Words are truncated to 16 bits. In the 2-telegram type kW can overflow.

### 3.10 TimespanConverterTemplate, NEW (`CS/TimespanConverterTemplate.cs:28-52`)
- `[days][hours][minutes]` as 16-bit words.
- Output is `new TimeSpan(d,h,m,0).ToString()` in .NET "c" format: `d.hh:mm:ss`, with the day part omitted when 0. Hours > 23 roll into days.
- Encode: `TimeSpan.Parse`.
- Used by RM-2 / DFB (CTIDs 400002…).

### 3.11 UnicodeTextConverter (`CS/UnicodeTextConverter.cs:35-58`), write-only
- 15 telegrams. Text is UTF-16BE, one char per telegram. Unused telegrams are padded with `80 00`; longer text is truncated.
- Decode throws NotImplemented.

### 3.12 TimeprogConverterTemplate, TIMEPROG, 3 telegrams (`CS/TimeprogConverterTemplate.cs:42-124`)
- Per telegram, dh = start and dl = end, in quarter hours: `hh = q/4`, `mm = (q%4)*15`.
- `80 80` gives `00:00-00:00`. Slots are joined with `;`, giving `HH:MM-HH:MM;…;…`. q=96 gives "24:00".
- Encode: `"00:00-00:00"` → `80 80`; otherwise `q = h*4 + m/15` (truncates). Exactly 3 slots are required.

### 3.13 Timeprog03F1ConverterTemplate (`CS/Timeprog03F1ConverterTemplate.cs:55-180`)
- Sent as a service request `s03f1rd` / `s03f3wr` with `db=` holding 20 hex bytes.
- The 20 bytes are 10 **little-endian** uint16 values: minutes of day, as start/end × 5 slots.
- Display: `S-E;S-E;S-E;S-E;S-E`. `0xFFFF` is shown as `00:00`, and 1439 is shown as `23:59`.
- Encode:
  - Exactly 5 slots are required.
  - **Slots 4 and 5 are always written as FF FF FF FF.**
  - `"00:00-00:00"` is written as zeros (not FFFF).
  - "24:00" (1440) becomes 1439.
- Config fields `DayOfWeek`, `HeatprogNumber`, `ProgramType` and `HzkInstance` become XML attributes on the request.

### 3.14 NullConverterTemplate (Type STRING): decode and encode both throw.

### 3.15 Modbus (`CS/Modbus*.cs`)

Shared behaviour:
- Registers are big-endian, 2 bytes each (`SSB/ModbusMemoryDevice.cs:34-51`). A register with no value makes the whole value `null`.
- **Coils (FC1)** are expanded LSB-first: each bit becomes a 2-byte register `[0x00, bit]` (`SSB/ParameterStore.cs:1015-1031`).

**ModbusNumericConverterTemplate** (`:35-151`):
- Value = `Round(raw / Factor, DecimalPlaces, AwayFromZero)`.
- `NumericConverterDataType` defaults to 1, which is a signed 16-bit short. **It never appears in the XML.** The `<DataPointType>` element (SS/SS10/SS100/SSM10/US) is **not used for decoding**. So **every Modbus numeric is a signed int16, including DataPointType US.**
- **No 0x8000 sentinel** (the `IsNull*Value` hooks return false).
- Factors in the data: 1, 10, 100, and 0.1 (SSM10, meaning ×10).
- Encode: `decimal.TryParse(NumberStyles.Float)` (exponent allowed) → `ToInt64(Round(v*Factor, AwayFromZero))` → 2 bytes, big-endian.

Other Modbus converters:

| converter | decode | encode | ref |
|---|---|---|---|
| ModbusCoilBit | 1 byte gives `b[0]`; 2 bytes give `b[1]`, as "0" or "1" | int or "true"/"false"; anything > 0 gives `FF 00`, else `00 00` | `:37-69` |
| ModbusHoldingBinaryReadOnly | `bit(Bitnumber) == OnValue` gives "1" or "0" | – | `:54-64` |
| ModbusDate (2 regs) | `[day][month]` → `dd.MM` in year 1; a 0 in either gives null; 29.02 throws | an empty string encodes as zeros | `:47-75` |
| ModbusTime (2 regs) | `[hour][minute]` → `HH:mm` | – | `:47-68` |
| ModbusRunDuration and ModbusKSUINTReg2 (2 regs) | `r0*1000 + r1`, unsigned | `[v/1000][v%1000]`, C# truncation | `:42-68` |
| ModbusOrderNumber (5 regs) | `D4 D4 D2 "-" D4 D1`, range-checked (otherwise throws) | – | `:47-79` |

## 4. Mismatches and bugs in wism

wism implements only **5 of 23** converter types (`J/ismseven/TelegramService.java:76-87`): Numeric16, Numeric32, Mixer, BinaryReadOnly and BM2Date. Every other type is logged as "no converter impl" and gets no value.

1. **Missing converters.**
   - Missing types: Timeprog, Timeprog03F1 (420 params), SolarStatistic, DateTime, BM2Time (23), Timespan (new), Unicode, and all Modbus types (2256 converters, the WRS-* devices).
   - READONLY_Bit* are registered under the wrong XML names `ReadOnlyBit0To3ConverterTemplate` / `ReadOnlyBit4To7…` (`J/model/data/converter/ConverterTemplateConfig.java:32-33`). The real names are `READONLY_Bit0to3ConverterTemplate`, so these are never parsed.
   - `TIMESPAN_DD_HH_MM` and `TimespanConverterTemplate` are missing from `ParameterType`/`ConverterTemplateConfig`. JAXB would drop or null them **(inferred)**.

2. **SSPR and IntDiv60 use factor 0** (`J/model/data/converter/ParameterType.java:13,18`).
   - Read: `raw/0.0` gives Infinity or NaN, and `new BigDecimal(Infinity)` throws NumberFormatException (`J/ismseven/converter/dataconverter/Int16Converter.java:88-91`). There is no try/catch in `TelegramService.convertTelegramBundleResponse` **(inferred: this aborts the whole bundle)**.
   - **Write: `(v-0)*0 = 0`, so any write to SSPR "Brennerleistung %" (burner output) sends 0** (`Int16Converter.java:42-50`). This is safety-relevant.
   - App behaviour: SSPR is a custom 20/51 conversion; IntDiv60 is ×60 / ÷60 (`CS/NumericConverter16Template.cs:66-89,249-257`).

3. **Write rounding.** wism computes `Math.round(BigDecimal…intValue())` (`Int16Converter.java:44-45`). `intValue()` truncates first and `Math.round(int)` does nothing, so wism truncates toward zero. The app rounds half away from zero (`CS/NumericConverter16Template.cs:149`).
   - "21.55" in SS10: wism 215, app 216.
   - "-0.05": wism 0, app -1.
   - "2.5" in SS: wism 2, app 3.

4. **Negative SC write:** `intToHex(result)` without `& 255` (`Int16Converter.java:48`) produces `0xfffffffb`. The type is not in the current data, so this is latent.

5. **BM2Date is wrong** (`J/ismseven/converter/dataconverter/BM2DateConverter.java:20-28`). wism treats dh as the month and dl as the day, outputs `dd.MM` with no year, and also treats `00 00` as null.
   - The app uses packed bits with year/month/day and outputs `dd.MM.yyyy`; `00 00` is 01.01.2000 (`CS/BM2DateConverterTemplate.cs:29-41`).
   - Example: 0x3254 is "21.03.2025" in the app and "84.50" in wism.
   - wism also has no write path.

6. **Mixer is inverted.** In `J/ismseven/converter/dataconverter/DoubleConverter.java:41-44,67`, `high` is the **Close** telegram and `low` is **Open**. `MixerStateConverter.java:31-39` then maps `hdl` (Close) to 2 and `ldl` (Open) to 1.
   - The app maps Open.dl to 2 = "Auf" and Close.dl to 1 = "Zu" (`CS/MixerStateConverterTemplate.cs:40-52`).
   - Result: wism reports "Auf" while the mixer is closing.

7. **UINT32 sign:** `hdh<<24 | …` returns a Java `int` (`J/ismseven/converter/dataconverter/Int32Converter.java:42-44`). Values ≥ 0x80000000 come out negative; the app uses uint (`CS/NumericConverter32Template.cs:55`). The write split (`Int32Converter.java:32-36`) is correct.

8. **BOOL output:** wism returns a Java Boolean; the app returns the strings "True"/"False". Both apply the 0x8000 sentinel and the `>0` rule, so values agree. wism writes BOOL only when it gets a Java `Boolean`.

9. **Output representation.** wism returns an `Integer` when decimals == 0 and a `double` otherwise (`Int16Converter.java:92-96`), so you get `20.0` where the app gives `"20"`. Numerically the same, but not byte-identical. Read rounding (BigDecimal HALF_UP on a double) gives the same result as the app for every factor/decimals pair in the data, since decimals always equals log10(factor) or is 0.

10. **BinaryReadOnly:** consistent with the app for the current data (`J/…/BinaryReadOnlyConverter.java:36-41`). It does not support the "no Bitnumber means whole-value compare" mode or Type UC. The generic `fromIsm` (`:24-31`) returns `value != 0` and ignores Bitnumber; the TelegramService special-cases around this.

11. **`snr` (ServiceReadNumber / ServiceWriteNumber) is never sent.** `J/ismseven/TelegramService.java:116-121,217-218` and `InfoNumberRead` have no snr field. The app sets `snr` on reads and writes (`SSB/TelegrBundleRequestFactory.cs:810-821`). **148 read / 115 write converters** need it, so wism reads or writes the wrong service for these **(inferred: the gateway falls back to the default infonumber service)**.

12. **Wire byte format:** wism sends `"0x" + Integer.toHexString(i)`, lowercase and unpadded (`J/ismseven/converter/dataconverter/DataConverter.java:27-29`). The app sends `0x%02X`. This evidently works with the gateway, but the new bridge should copy the app.

13. **No eBus5 five-infonumber batching** (`SSB/TelegrBundleRequestFactory.cs:200-265`) and no Timeprog03F1 service telegrams in wism. These are protocol-level gaps rather than converter gaps.

14. **wism data is outdated** (section 2). Concrete wrong values come from TelegramNr 69 vs 71 (390012), the Modbus addresses (660295/6), and the US vs SS10 type on CHA 270031-34.

15. **Multi-telegram values are lost after the first read (root cause of the HA "Anzahl Brennerstarts" (number of burner starts) = 0 problem, see section 6).**
    - wism gives every telegram of a parameter its own seq: `A;<ptId>`, `B;<ptId>` (`J/ismseven/TelegramService.java:62,217-218`).
    - In the app's protocol, `A` means ONE2ONE and `B` means ONE2MANY. Multi-telegram parameters are requested with **one shared** seq, `C;<mapIx>;<in1>;<in2>…` (MANY2ONE, `SSB/TelegrBundleRequestFactory.cs:381-387`). Consecutive response entries with that same seq are joined (`SSB/TelegrBundleResponseEnumerator.cs:97-99,137-158`).
    - wism's `DoubleConverter` only combines the halves if **both arrive in the same bundle** (`J/ismseven/converter/dataconverter/DoubleConverter.java:50-70`); otherwise it returns `null`.
    - The ISM7 push only resends the telegram that changed, so every UINT32 counter and the Mixer become `null` after the first push.
    - Seen in the reference log for 18033 Brennerstarts (burner starts), 18034 Netzbetriebsstunden (mains-on hours) and 4002 Mischermotor (mixer motor).

## 5. Test vectors

Files:
- A JSON test-vector file (227 synthetic entries plus 57 from the reference log; see below). The vector files are not part of this repository yet; they are meant to become test fixtures.
- Generator: a small .NET program that contains the converter method bodies copied verbatim from the decompiled C#, run on .NET 10. The app's own DLLs were not executed.
- So the vectors reproduce exact .NET `decimal`, `Math.Round`, `DateTime` and `TimeSpan` formatting semantics.

Entry schema:
```json
{"converter":"NumericConverter16Template","config":{"Type":"SS10"},
 "direction":"decode"|"encode","hex":"00d7"|null,"value":"21.5"|null,
 "error":false,"exception":"FormatException"?,"note":"…"?}
```
- `hex` is the concatenated bus bytes in the order described in section 3.0 (dh before dl, telegrams in `TelegramNumbers` order).
- `value` is the app's display/exchange string. `null` with `error:false` means "not available". `error:true` means the app sets ParameterState.Error with value null on decode, or refuses the write on encode.
- Coverage: every converter type in the data, plus SC/UC and the uint32 Modbus path.
- The vectors cover:
  - the 0x8000 / 0xFFFF / 0x8080 sentinels
  - signed and unsigned edges
  - AwayFromZero midpoints
  - 16-bit overflow on write
  - parser quirks ("21,5" → 2150, "1e2" rejected in Numeric16 but accepted in Modbus)
  - TIMEPROG and 03F1 slot rules
  - the Mixer direction
  - BM2Date bit packing
  - SolarStatistic overflow
  - TimeSpan normalisation

Real-data vectors from the reference log of legacy wism 3bc9938:
- 57 representative cases are appended to the main vector file.
- All 679 cases are kept in a separate full log-vector file.
- Extra fields on these entries: `source`, `ptid_wism`, `ptid_new`, `name`, `wism_value`. Where only part of a value arrived, `hex_partial` uses `????` for the missing telegram.
- They include negative SS10 values (for example fe70 → -40) and the Brennerstarts / Netzbetriebsstunden UINT32 values.
- The main file now has 284 entries.


## 6. Why "Anzahl Brennerstarts" (number of burner starts; CGB-2, wism ctId 18033 / new 180033) shows a constant 0 in HA

Log line numbers are 1-based in the reference installation's legacy-wism log (not published).

**Answer: the raw value is present and not 0. wism publishes `null`, and HA turns that into 0.**

1. **Definition.** It is a `NumericConverter32Template` UINT32 with TelegramNrHigh=551 and TelegramNrLow=550. This is the same in wism's XML (`converter.xml:4202-4206`) and the new XML (`converter.xml:4321-4325`).
   - The app decodes it as `uint32 = in551<<16 | in550`, with no sentinel (§3.2).
2. **The first full bundle is decoded correctly.** Log line 33 (tbres ts 16:15:47) contains `se="A;18033" in="551" dh=0x0 dl=0x0` and `se="B;18033" in="550" dh=0xFA dl=0x86`. That is 0x0000FA86 = **64134**. wism published 64134 (log lines 207/208), which matches the app logic (see the test vectors, §5).
3. **Later pushes contain only the changed low word.** Log line 781 (tbres ts 17:03:48) has only `se="B;18033" in="550" dh=0xFA dl=0x87` (= 64135). `DoubleConverter` cannot find in=551 in that bundle and returns null. wism then publishes `{"ctId":18033,…,"state":"OK"}` **without a `value`** (lines 791/792).
4. **HA turns null into 0.** The Home Assistant MQTT sensor of the reference installation uses `value_template: '{{ value_json.value | default(0) }}'`, which gives **0**. It stays at 0 until the next full read (wism restart).
5. **The same happens to 18034 Netzbetriebsstunden (mains-on hours).** It reads 0x00016F2F = 93999 at first, then gets low-word-only pushes 0x6F30..0x6F33 and is published as null. It also happens to **4002 Mischermotor** (mixer motor) (four Open-only/Close-only pushes become null). Note that Netzbetriebsstunden needs the high word (=1), so a "low word only" fallback would be wrong as well.
6. **Real value now:** **64135** burner starts (high word 0, low word 0xFA87).

**What the new bridge should do:**
- Request multi-telegram parameters the way the app does, with one MANY2ONE seq `C;idx;in1;in2`.
- **Also** cache the last OK bytes per (bus address, infonumber) and recombine them when a push brings only part of the value **(inferred: the app relies on the gateway returning every telegram of a MANY2ONE seq together; if one is missing it zero-fills and logs an error, `SSB/ResponseEntryJoinedTelegrams.cs:35-39`)**.
- Also note: the low word 0xFA87 is close to 0xFFFF. When it wraps, high and low change together, and only a correct join or cache gives the right value.
- On the HA side, `| default(0)` hides missing values. Better choices are `default(none)` / `this.state`, or an availability template.

**Real-data check of the other wism values:**
- The reference log has 834 pushes (679 unique byte/value cases). I re-decoded them with the copied app logic (research tooling, not published).
- **All complete cases match wism numerically:** SS10 603, US 63, UINT32 2, Mixer `0000 0000`, BinaryReadOnly 1. 131 of them differ only in string form ("37" from the app vs "37.0" from wism).
- The **only** failures are the 11 partial multi-telegram pushes described above.
- None of the reference installation's parameters use SSPR, IntDiv60 or BM2Date, so those wism bugs are not visible there.
