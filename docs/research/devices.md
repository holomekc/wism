# Device detection, parameter availability and naming (WOLF Smartset 4.0.7 vs. legacy wism)

> **What this is:** research notes on how the official client detects bus devices, decides
> which parameters a device has, and names and groups them, compared with the legacy Java
> wism. Derived from analysing the official WOLF Smartset PC software 4.0.7 (decompiled) and
> live traces of a reference installation. Date: 2026-12-03.

Path conventions:
- `SRC/` = the decompiled official client; paths are relative to the decompiled assemblies.
- `DATA/` = the decrypted data files of the official client (the "new" data; see `converters.md` §1).
- `WISM/` = the legacy Java wism (`wolf-ism-seven-mqtt`, commit 3bc9938); paths are relative to its main Java package.

Statements marked **(inferred)** are my interpretation and are not read directly from code.
The simulations in this report were done with research helper scripts (Python: condition transpiler and topology simulator, `sim.py`), which are not part of this repository.

---

## 0. TL;DR

1. **Device detection does not use the data.**
   - It is hard-coded in `BusconfigMetaData.GetDeviceInfo` (bus address + `did`) and `BusconfigInstanceWriter.UpdateBusconfigStep1`, which interprets a handful of "busconfig infonumbers" read per device.
   - `device.xml` `SoftwareNumber`/`WRSDeviceIds` are informational only and never used for matching.
   - Port both classes 1:1. That is roughly 900 lines of C#.
2. **The set of parameters a device has is not "all PTIDs in the template range".** It is:
   - every `gui.xml` ViewTemplate that references the device's DTID,
   - and within it, every ParameterReference whose `ChooseConditionId` is met,
   - minus parameters whose descriptor `RemoveConditionId` is met,
   - minus `NoDataPoint`.

   Conditions are 1058 small compiled C# predicates over the bus topology and preloaded values. All 1058 transpile mechanically; this was verified with a research transpiler script (`sim.py`, not part of this repository).
3. **Multiple instances.**
   - InstanceId = `PTID*100000 + deviceIndex`.
   - Reads go to `ReadBusAddress`, writes to `WriteBusAddress`. These differ for BM, HG, KM, SM and RM-2.
   - MM/MK/WW instances run 1..7 on distinct addresses.
4. **Names.**
   - The German descriptor `Name` is the dictionary key.
   - `Comment` is the service code (MI03, HG01, …).
   - Grouping comes from the ViewTemplate `GroupName`/`TabName` with `#…X…#` replaced by the device index.
   - Identical names inside one template are mutually exclusive variants (MI03 × 4), and only one survives the conditions.
5. **wism (3bc9938) is a partial port of step 1, with several inversions.**
   - It holds a single device per template, so a second MM or MK collides.
   - `getValue` ignores the bus address.
   - It exposes every PTID in range. On the reference installation that is 340 entities, where the app shows ≈158.

---

## 1. Inputs

### 1.1 System config response
`SRC/Wolf.SocketServer.ISMInterface/SystemconfigResponse.cs`:
```xml
<read-systemconfig-response sid="..">
  <gateway type="Link" softwareNumber="0" softwareVersion="450" wlan="true" g3="false"/>   <!-- not mapped by the app class -->
  <busconfig type="ebus"><busDevices>
     <busDevice ba="0x8" sv="0x70" sr="0x1" cfg="0x405A" did="0x21"/> ...
  </busDevices></busconfig>
  <modbusconfig><busDevices><busDevice ba="1" sv=".." ty="0"/> ...</busDevices></modbusconfig>
</read-systemconfig-response>
```
- `ba` is the read bus address.
- `sv`/`sr` are the software version and revision.
- `cfg` is the device configuration bitmask:
  - low byte = CWL variant;
  - bit 0x40 on HG = "has system hot-water storage";
  - on BM-2, 0xC000 (inferred: AFB/mixer flags; not used by the app).
- `did` is the WRS device id.
- Change detection (`SystemconfigResponseExtension.IsEqual`) compares `ba`, `sv`, `sr` and `did`, not `cfg`. On a difference the app logs "SystemconfigChanged" (`ResponseHandler.cs:93`) and rebuilds the whole busconfig. The bridge should do the same.
- The gateway firmware comes from `ISMConfigResponse` (`ism-softwareversion`) and feeds `Busconfig.GetGatewayFirmware()`. It is used in a few conditions and for `EnableEBus5InfoNumberTelegram`.

### 1.2 DTID numbering (new data)
- `DeviceTemplateId` uses ×10000:
  - eBus: DHK_BM 10000 … FHA 460000;
  - Modbus: 660000–710000.
- The old data used by wism is ×1000, and lacks RM-2, DHK_RM-2, WWSystem_RM-2, CGB-2-75100, TGB-2, DFB, FHA and WRS-CKL Pool.
- Rules:
  - PTID equals CTID;
  - template = `id/10000*10000`;
  - instance id = `ptid*100000 + deviceIndex` (`LuCon.Common.Utilities/ParameterId.cs`).

---

## 2. Detection algorithm (app)

### 2.1 Phase A — map each `busDevice` to a DeviceInfo
`SRC/Wolf.Common.BusconfigInterface/.../BusconfigMetaData.cs`:
- `GetDeviceInfo` is at :654-806.
- Tables are at :100-473.
- The first matching rule wins.

```
fn device_info(ba, did, sv, sr, cfg) -> DeviceInfo{dtid, type, read, write, err, index, cfg_index, infonumber_value}
 1 CWL   : ba∈{0x3C,0x7C} && did∈{0x15:1,0x16:2,0x11:3,0x14:4,0x12:5,0x17:6,0x19:7,0x1A:8}
           && (cfg & 0xFF)∈{33,34}            -> CWL, cfg_index=n, write=ba, err=0x8B
 2 CWL-2 : ba∈{0x3C,0x7C} && did∈{0x50:1,0x55:2,0x51:3,0x52:4,0x53:5}  -> CWL_2, cfg_index=n, write=ba, err=0x8B
 3 BM    : ba∈BM_TABLE && did==0x18           -> BM,   index/write from table, infonumber_value (768,1537..1543)
 4 BM-2  : ba∈BM_TABLE && did==0x20           -> BM_2, index/write from table
 5 RM-2  : ba==0x35 && did==0x38              -> RM_2, write 0x30, index 0
 6 DFB   : ba∈BM_TABLE && did==0x37 && dec("{sv:x}.{sr:x}")>=1.21 -> DFB   (BuildSoftwareVersion :585-615)
 7 HG    : ba∈{0x08:1,0x18:2,0x38:3,0x78:4,0xF8:5}, write {0x03,0x13,0x33,0x73,0xF3}
           dtid = WRS_MAP[did]  (unknown did => exception)
 8 KM    : ba==0x15 && (did==0x31 || (did==0x14 && sr∈{0x29,0x20})) -> KM, write 0x10, index 1
 9 MM    : ba∈0x51..0x57 && did∈{0x14,0x12,0x1E,0x31} -> MM, read=write=ba, index=ba-0x50
10 SM1   : ba==0x76 && did==0x15 -> SM1, write 0x71, index 0
11 SM2   : ba==0x76 && did==0x16 -> SM2, write 0x71, index 0
   else  : ignored
```

**BM_TABLE (read → write, index).** Same table for old BM, BM-2 and the old-style MK/DHK virtual devices:
| idx | 0 | 1 | 2 | 3 | 4 | 5 | 6 | 7 |
|---|---|---|---|---|---|---|---|---|
| read | 0x35 | 0x75 | 0xF5 | 0x1C | 0x3C | 0x7C | 0xFC | 0x24 |
| write | 0x30 | 0x70 | 0xF0 | 0x17 | 0x37 | 0x77 | 0xF7 | 0x1F |

**BM-2 virtual circuits** (`GetHkAddress`, `hk4BM_2`, :640):
- idx 0 → read 0x35, write 0x30.
- idx 1..7 → 0x85..0x8B, read = write.

These addresses are answered by the BM-2 master **(inferred)**; the reference log does show 76 replies from 0x85.

**WRS_MAP (HG did → template):**
| did | template | did | template |
|---|---|---|---|
| 0x06 | CGB | 0x1D | CGG-2 |
| 0x1C | CGU-2 | 0x1A | COB |
| 0x11 | R1-2 | 0x13 | R21 |
| 0x12 | R3 | 0x21 | CGB-2 |
| 0x22 | MGK-2 | 0x23 | TOB |
| 0x25 | BWL-1S | 0x26 | FGB |
| 0x34 | CGB-2-3855 | 0x33 | COB-2 |
| 0x32 | CGG-3 | 0x29 | CHA |
| 0x40 | FHA | 0x35 | TGB-2 |
| 0x36 | CGB-2-75100 | 0x1E | TEMPORARY_BWS (resolved in phase C) |

**Modbus** (`ModbusBusconfigMetaData.cs:16-75`, from `<modbusconfig>`):
| ba | ty | Device | Index |
|---|---|---|---|
| 1..9 | 0/1 | WRS-K | ba−1 |
| 1..9 | 2 | HKVS | ba−1 |
| 1..9 | 3 | IK (cooling) | ba−1 |
| 1..9 | 4 | Pool (ModbusBloc) | ba−1 |
| 10..14 | — | WPS-BHKW | ba−10 |
| 20 | — | WRS-CKL Pool | — |

- Modbus devices are always visible.
- Heat pumps (BWS/BWL/BWW/BWL-1S/CHA/FHA) are eBus HG devices.

### 2.2 Phase B — preflight (busconfig infonumbers)
`FindBusconfigInfonumbers4Device` (:626, table :475-583).

For each mapped device, read these infonumbers from its read address. Values are keyed by **(device, infonumber)**, not by infonumber alone.

| Device | Infonumbers |
|---|---|
| BM | 755 |
| BM-2 idx 0 | 10163, 10162, 10185, 10165, 10920, 10812, 10130 |
| BM-2 idx > 0 | 10185, 10165 |
| DFB | 9029, 10185 |
| CGB | 16, 2751 |
| CGB-2, MGK-2, TOB, COB-2, CGB-2-3855, CGB-2-75100, TGB-2 | 10033, 10075, 2751, 10804, 10805 |
| COB | 16, 321, 2751, 2651 |
| CGU-2, CGG-2 | 321, 377, 2751 |
| R1-2, R21, R3 | 321, 104, 2751 |
| CGG-3 | 2751, 10075, 10076 |
| FGB | 10075, 10076 |
| TEMP_BWS | 6118, 6000, 6004 |
| BWL-1S | 12000, 12002, 10871 |
| CHA, FHA | 13081, 13002, 13004, 13006 |
| MM, KM | 2593 |
| SM2 | 961 |

The value is decoded with the converter of that template (`ConverterTemplateConfig.GetConverterTemplateByTelegrNumber` within the template range, `:124`).

### 2.3 Phase C — `UpdateBusconfigStep1`
`SRC/LuCon.SocketServer.SocketServerBase/.../BusconfigInstanceWriter.cs:318-1460`.

```
bms = BMCollectionWrapper()                              # :23-95
for d in sorted(devices, BMs first):
  BM   (:326-443): visible = v(755)==info_value || (idx==0 && v(755)==null)
  BM-2 : visible; fw = v(10185) ?? (v(10165)!=null ? 120 : 110)
         if idx==0: afb = bit0<-(10163&0x4000), bit1<-(10163&0x8000), bits2..7<-(10162 bits0..5)
  RM-2 : visible; SystemHasBM0Master = true
  DFB  : visible; if v(9029)==1: DeviceIndexDfb0 = idx
BM0Master = CalculateBM0MasterMode()                     # :276-316
  old BMs exist         -> count(BM)==1
  no BM-2@0 or no fw    -> false
  fw < 200              -> count(BM-2)==1
  fw >= 200             -> count(BM-2)==1 && (v(10812)>0 || v(10130)>0)
SM1 (:444): cfg 1.  SM2: cfg=v(961); circulation if v(961)∈{1..7,9,10,13};
     if BM-2@0: add ZirkSol virtual (idx 1, 0x85)
HG  (:479-1367):
   circulation = v(2751|10804|10805 or HP-specific)∈{1,2,3}           # DoHgCirculationCheck :186
   TEMP_BWS -> v(6118): 1..11 BWS-1, 12..22 BWL-1, 23..27 BWW-1        # DoSpecialHeatPumpConfiguration :1687
   BWS/BWL/BWW cfg from 6000 (BWL-1 excludes 3,4,8,9); BWL-1S from 12000/10871; CHA/FHA from 13081
   idx>1  : fixed cfg_index per type, no virtual devices
   idx==1 : per-type table over 10033/10075 (or 16/321/2651/377/104)
            -> InstallationConfigIndex, SystemHotWaterStorageIndex=0, IsCombinedDevice,
               AddDHKIfBM0Exists / AddWWSystemIfBM_2_0_Exists (only if cfg & 0x40)
            flag "MM exists" suppresses DHK for some types
CWL, Modbus (:1368): visible
KM  (:1379): cfg = CreateKMConfigOnInfonumber(v(2593))   # :1462, cases 1..16
MM  (:1398-1458):
   0x51 & host KM (did 0x31 / 0x14+sr 0x29|0x20) -> MM-on-KM, cfg = KM cfg
   0x51 & did 0x12 -> host R3, cfg 8, AddMK
   0x51 & did 0x1E -> host BWS;   did 0x25 -> host BWL-1S
   else -> CreateMMConfigOnInfonumber(v(2593))            # :1592
           case 1: MK; if HasBM(idx)||HasBM_2_0: HotWaterStorageIndex=idx, +WW_BM-2 if BM-2@0
                   else SystemHotWaterStorageIndex=idx
           case 2,4: MK;  case 3: DHK+MK;  ... case 8: MK (heating circuit)
```

**Virtual devices** (`CreateVirtualDevice` :169):
| Virtual | Created when | idx | read/write |
|---|---|---|---|
| DHK / DHK_BM-2 / DHK_RM-2 | the BM at idx 0 exists | 0 | 0x35/0x30 |
| MK_BM-2 | BM@0 is a BM-2 | n (= MM idx) | 0x84+n (read = write) |
| MK (old) | BM@0 is an old BM or RM-2 | n | BM_TABLE[n] |
| WW_BM-2 | MM cfg 1 with BM-2@0 | MM idx | 0x84+n |
| WWSystem_BM-2 / _RM-2 | HG cfg & 0x40 and BM-2/RM-2@0 | 0 | 0x35/0x30 |
| ZirkSol | SM2 with circulation and BM-2@0 | 1 | 0x85 |

A virtual device can be created twice, e.g. a DHK by the heat generator table and again by
a mixer or cascade module. `FinishBusconfig` (:429-462) keeps one device per
(read address, device type, template): the first copy's position with every property of the
last copy (`DeviceBo.AssignPropertiesFrom`), so the module that added it last is the host.

Defaults (`DeviceBo`):
- `HotWaterStorageIndex = −1`, `SystemHotWaterStorageIndex = −1`, `HostDeviceTemplateId = −1`.
- Hosted devices carry `HostDeviceTemplateId` and `HostDeviceIndex`. These are used by conditions and naming.

### 2.4 Phase D — step 2 / preload and firmware
`BusconfigWriter.ProcessSystemconfigResponseAsync` (:66-267; step 1 at :86-104, preload at :116-187).

1. **Preload.**
   - For every visible device, read every `device.xml` ParameterReference with `Preload="true"` (585 in total) at the device's index.
   - Converters with a `BusconfigProcessingType` (Firmware / Serial / ProductionYear / ProductionWeek) feed DeviceBo fields.
2. **Computed firmware** (`HasFirmwareVersionComputed` :833):
   - Formula: `(sv*1000+sr)*100000`, plus the converter value of the Firmware-type telegram (e.g. 410).
   - Applies to BM, CGB, COB, CGG-2, CGU-2, R1-2, R3, R21, MM, KM, SM1 and SM2.
   - For DFB the 10185 value appears to be added twice **(inferred)**.
3. **9024 override** (:140): if any device reports 9024 ∈ {1,2} (a cooling circuit), set `BM0Master = false`.
4. **Then** `FinishBusconfig` (:429; merges devices created twice, see §2.3) and `CreateAllParameters` (§4).
5. **Error-state subscription** goes to `ErrorStateBusAddress` (`PatchErrorStateBusAddress` :371, `SubscribeErrorState` :380-405).

---

## 3. Read vs write addressing, multiple instances

**Reads.**
- Reads go to `device.ReadBusAddress` (`ParameterStore.cs:569`, `TelegrBundleRequestFactory.cs:365`).
- The response is attributed to `(read address, infonumber) → device → ptid*100000+idx`.

**Writes.**
- Writes go to `device.WriteBusAddress` (`TelegrBundleRequestFactory.cs:208-217`).
- Time-program 03F3 writes on BM-2 use `GetWriteAddressBM_2` (0x35 → 0x30, :808).
- Virtual MK_BM-2 instances use 0x85.. for both read and write.

**5-infonumber bundles.** `EnableEBus5InfoNumberTelegram` is a per-template flag for 5-infonumber read/write bundles, gated by gateway firmware.

**Multiple instances.**
- Up to 5 HGs (cascade, idx 1..5).
- Up to 8 BMs (idx 0..7).
- MM idx 1..7, each spawning MK/WW idx n.
- Modbus WRS-K idx 0..8.
- The same PTID exists once per instance, so all keys must include idx.
- Conditions see only `This` (the instance) and topology queries such as `HasMK(n)` and `HasBM(n)`.

---

## 4. Parameter availability

### 4.1 Algorithm
`BusconfigWriter.CreateAllParameters` :692-799.

```
for dev in visible_devices sorted by (DeviceTypeSortOrder, index):
   ctx = Ctx{bus: busconfig, user: None, this: dev, V: |ptid| value[ptid*100000 + dev.idx]}
   if dev.type == ModbusBloc:
       add every PTID of device.xml ParameterReferenceList not NoDataPoint; continue
   for vt in gui.ViewTemplates where vt references dev.dtid:
     for ref in vt.ParameterReferences:
        if !cond(ref.ChooseConditionId)(ctx): continue          # topology only (139 distinct, 0 value-based)
        id = ref.ptid*100000 + dev.idx
        if exists(id): continue
        desc = parameter.xml[ref.ptid]
        if cond(desc.RemoveConditionId)(ctx): continue          # 883 distinct, 616 value-based
        add_dependent(sub_dialogs hierarchies, "(x)"->idx)      # AddDependentParameterRequests :822
        if !desc.NoDataPoint: add(id, flags=GetBundleTypeFlags) # :801
```

**Poll and push flags.**
- `!ExpertOnly` or schema PTID → SubscribeOnConnect (push).
- `ExpertOnly` → RecurringPull.
- NO_DISPLAY, GatewayCall and Null converters are not polled.

**ExpertOnly.** `ParameterDescriptorReference.ExpertOnly` defaults to **true**. The XML carries only `ExpertOnly="false"`.

### 4.2 Condition language
- Location: `SRC/LuCon.Common.ConditionService/`.
- Size: 1058 classes `C_*`, plus True and False.
- Interface: `Met(IBusconfig, IUser, IThis, GetValueDelegate)`.

**Grammar.**
- Operators: `! && || == != < <= > >=`.
- Values: lifted `decimal?` literals `(decimal?)N` / `Nm`, `.HasValue`, `null`.
- Calls: `Busconfig.X(args)`, `This.X()`, `User.IsApp()/IsExpert()/HasReadOnly()`.
- No arithmetic or loops.
- A regex transpiler handles 1058/1058 (research script `sim.py`, not published).

**Predicate frequency:**
| Predicate | Uses |
|---|---|
| HasMK | 353 |
| CfgIdx | 346 |
| HasSpeicher | 305 |
| HasAFB | 290 |
| HasWWSystemspeicher | 187 |
| HasBM | 173 |
| IsBM0Master | 109 |
| GetFirmwareComputed | 93 |
| HasDFB, IsHostOfMM1, EnsureSmartHome, GetGatewayFirmware, … | fewer |

All predicates are implemented in `BusconfigInstanceReader.cs:260-816` (IThis at :16-189), about 80 small methods.

**Value dependence.**
- Every value referenced by a Remove condition (314 PTIDs) is a Preload PTID, except 190007 (ISM).
- So step 2 provides everything needed before selection.

**Examples:**
- `C_650 = HasOneSystemMixedCircuit && HasMK(1) && !HasBM(1) && !HasHK`
- `C_2129 = HasMK(1) && This.IsDeviceIndex1() && !HasBM2(0)`
- `C_2049/C_2055/C_2057/C_2154` pick one of the four MI03 variants (below).

**User-dependent conditions.**
- 40 conditions contain `User != null && !User.IsApp()`, i.e. app-only parameters.
- For existence, use `User = None`, as the app server does.
- Read-only rules:
  - gui ReadOnlyConditionId:
    - C_0 = `User==null||User.HasReadOnly()`, 9946 refs;
    - C_138 = `!HasBM(This.idx)||User==null||ReadOnly`, 261 refs;
    - True, 436 refs.
  - Parameter ReadOnlyConditionId: True 3066, False 2444, plus C_1461, C_2594, C_2600.
  - Bridge: evaluate writability with a user that has `HasReadOnly=false, IsApp=false`; the gui rule must also be satisfied.

**ClientChooseCondition** (864 parameters).
- JS-like expressions on live values, e.g. `PTID[360066] == 2 || …`.
- Evaluated client-side via Jint after `PrepareRuntimeCondition` (`ConditionStringParser.cs`).
- Optional for the bridge; map it to entity *availability*.
- Min/Max conditions are dynamic only for Modbus (PTID references).

### 4.3 Effort estimate
| Part | Size |
|---|---|
| Phase A (BusconfigMetaData + Modbus) | ~350 LOC Rust |
| Phase C (Step1 incl. KM/MM/heat-pump tables) | ~700 LOC |
| Phase D (preload, firmware, 9024) | ~150 LOC |
| IBusconfig/IThis predicates | ~400 LOC |
| CreateAllParameters + sub_dialogs dependency | ~200 LOC |
| Conditions | generated at build time (≈1058 fns, ~6k LOC generated) |
| Time programs, schema view, Jint client conditions | deferrable |

**Total hand-written: about 1.5–2k LOC.**

---

## 5. Naming and grouping

**Entity names.**
- `parameter.xml` `Name` is German and is the dictionary key (`TextServiceImpl`, `TextTable` Wordbook keyed by DEU). `dictionary.xml` has DEU, GBR, ….
- `Comment` is the service code (MI01–MI17, HG01…, A00…, WP001). The app prefixes it only in expert views (`ParameterDescAssembler.cs:17`).

**Units.** `UnitName`, overridden by `InternalUnitName` (e.g. `Wh;kWh;MWh` for auto-scaling) (`ParameterDescAssembler.cs:105,123`).

**ViewTemplate fields** (`gui.xml`):
- `Menu`: "Benutzer" (user) or "Fachmann" (installer/expert).
- `TabName` and `GroupName`, e.g. "Mischerkreis #MMX#" (mixer circuit) → "Mischerkreis 1", "Warmwasser 1" (DHW 1), "Wärmeerzeuger 1" (heat generator 1), "Direkter Heizkreis" (direct heating circuit).
- `SortId`, `IsExpertView`, and `GroupNameEditableType` (HeatCircle / WarmwaterCircle).

**Index replacement (`ReplaceId`, `MenuEntryCreator.cs:80`; `GuiServiceCommonImpl.cs:448-468`).** `#.*X.*#` is replaced by:
- the DeviceIndex in the group name;
- the HostDeviceIndex in tab and menu for hosted devices;
- the bus address for Modbus devices.

**Other naming rules.**
- "Gemeinsame Einstellungen" (common settings) was "Systemeinstellungen" (system settings) in the old app.
- Protocol group name: "<DeviceType> <idx>"; Modbus devices: "WRS-K <ba>".
- Short device name = template Name after "_" (`DeviceTemplate.GetDeviceTypeShortName`, `SystemServiceImpl.cs:1743`).
- Custom group titles live only in the portal DB (`IsGroupTitleEditable` :583, BM-2 firmware ≥ 240), so they are not available standalone.

**Multiple groups.** 878 parameters appear in more than one group.
- Pick one canonical group, for example the first by SortId in the "Benutzer" (user) menu, else "Fachmann" (installer). **(inferred)**

**Duplicate names in one template are variants.** Example — MI03 "Heizkurvenabstand" (heating-curve offset), all on telegram 273:
| PTID | Host / config | Remove condition |
|---|---|---|
| 40007 | host MM, cfg 1/2/3/4/7/8 | C_2049 |
| 40038 | host KM | C_2055 |
| 40060 | host R3, cfg 8 | C_2057 |
| 40089 | MM1 on BWS, cfg 8 | C_2154 |

Exactly one survives the conditions. Exposing all of them, as wism does, creates aliased entities.

### HA proposal
| HA concept | Source |
|---|---|
| HA device | one per DeviceBo (dtid, idx) |
| Device name | GroupName after index replacement (German data strings, see above: "Mischerkreis 1", "Warmwasser 1", "Wärmeerzeuger 1", "Direkter Heizkreis", "Systemeinstellungen"); fall back to "<ShortName> <idx>" |
| Device model | template name, e.g. CGB-2 |
| Device sw_version | firmware (computed or 10185) |
| via_device | the host device (HostDeviceTemplateId/Index) or the ISM gateway |
| unique_id | `<gateway-id>_<ptid>_<idx>` (stable; not dependent on the name) |
| Entity name | translated `Name` (DEU default, GBR optional); optionally suffixed with `(MI03)` from Comment |
| Unit | InternalUnitName / UnitName |
| Entity category | "Benutzer" (user) menu and !ExpertOnly → primary entity; ExpertOnly or "Fachmann" (installer) menu → config/diagnostic, disabled by default |
| Writable entity | evaluated read-only rules (§4.2) false → number/select/switch; else sensor |
| Availability | ClientChooseCondition (optional) |

---

## 6. Worked example — the reference installation (from its legacy-wism log)

**System config:**
```
gateway Link sw 450
ba=0x8  sv=0x70 sr=0x1 cfg=0x405A did=0x21   -> HG idx1, write 0x03, WRS 0x21 = CGB-2
ba=0x35 sv=0x2  sr=0x4 cfg=0xC000 did=0x20   -> BM-2 idx0, write 0x30
ba=0x51 sv=0x2  sr=0x8 cfg=0x10   did=0x14   -> MM idx1, read=write 0x51
```

**Preflight values:**
- HG 0x8: 10033=1, 10075=3, 2751=0, 10804=0, 10805=0. (10017=0 was read by wism only.)
- MM 0x51: 2593=8.
- BM-2 0x35: 10185=330, 10165=0, 10163=258, 10162=0, 10920=0, 10812=0, 10130=1.

**Step 1 under the app algorithm:**
1. BM-2@0:
   - firmware 330;
   - AFB mask 0 (258 has neither 0x4000 nor 0x8000; 10162=0);
   - fw ≥ 200, exactly one BM-2, and 10130 = 1 > 0 → **BM0Master = true**.
2. CGB-2@1:
   - per-type table with 10033=1, 10075=3 → InstallationConfigIndex 3, SystemHotWaterStorageIndex 0;
   - cfg 0x405A & 0x40 → **WWSystem_BM-2@0 (0x35/0x30)**;
   - no DHK (the MM flag suppresses it);
   - circulation none (2751/10804/10805 = 0).
3. MM@1:
   - did 0x14 with sr 0x8, so not a KM host;
   - 2593=8 → cfg 8 → **MK_BM-2@1 at 0x85/0x85**, host MM@1.
4. ISM@0.

**Detected:** ISM, BM-2/0, CGB-2/1, MM/1, WWSystem_BM-2/0, MK_BM-2/1. wism detected the same set.

**Parameters** (simulated with the 169 values known from the log; values the log does not contain are unknown):
| Device | App-selected | All PTIDs in range | wism published |
|---|---|---|---|
| ISM/0 | 14 | 14 | – |
| BM-2/0 | 25 | 73 | 66 |
| CGB-2/1 | 77 | 97 | 79 |
| MM/1 | 13 | 67 | 64 |
| MK_BM-2/1 | 25 | 135 | 117 |
| WWSystem_BM-2/0 | 4 | 15 | 14 |
| **Total** | **≈158** | 401 | 340 |

Of the MI03 variants only 40007 is selected. wism publishes all four, all bound to telegram 273 on 0x51.

**Contrast topologies** (simulated):
- A — CGB-2 + BM-2 + MM1 cfg 1: adds DHK_BM-2 (21) and WW_BM-2 (4).
- B — two MMs: MK_BM-2/1 and MK_BM-2/2 (25 each), MM/1 and MM/2 (21 each).
- B is exactly the case wism cannot represent.

---

## 7. wism (3bc9938) — defects versus the app

1. **One device per template.**
   - `db/DeviceDatabase.java:20` uses `Map<DeviceTemplateId, Device>`, and `:36` does `ctId/1000*1000`.
   - Topics are `Topic.DEVICES + "/" + deviceTemplateId` (`controller/PreparationController.java:221`).
   - There is no idx in parameter or topic ids, so a second MM/MK/BM/HG (cascade) collides.
2. **`getValue` matches the infonumber only** (`controller/DeviceController.java:1375`). It ignores bus address and device, so with two MMs (2593) or two HGs (2751) the first answer wins for all of them.
3. **`extendForBM` visibility is inverted** (`DeviceController.java:1361-1371`).
   - wism returns (not visible) when `755 == expected`.
   - The app shows exactly those, plus idx 0 without a value.
4. **BM-2 firmware** (`DeviceController.java:1321-1330`).
   - `(Integer) getValue(10165) == 120` throws an NPE when 10165 is absent; it should be "has value → 120".
   - It stores a hex string, which is unusable for `GetFirmwareComputed` comparisons.
5. **CWL** (`DeviceController.java:46-56, 1406-1425`).
   - did 0x19/0x1A (CWL index 7/8) sit in the CWL-2 list.
   - CWL-2 config indices are 9–13 instead of 1–5.
   - It compares the full `cfg` against 33/34 instead of `cfg & 0xFF`.
6. **Incomplete mapping tables.**
   - `STEP_4_MAP` (`DeviceController.java:73-93`) lacks FHA 0x40, TGB-2 0x35 and CGB-2-75100 0x36.
   - RM-2 and DFB are missing entirely.
   - MM did 0x31 is missing.
   - Modbus is ignored (`model/SystemConfig.java` maps only `busconfig`).
7. **BM role tracking and virtual-device indices.**
   - `isBm2` (`DeviceController.java:158`) means "last BM processed", not "BM at idx 0".
   - `addDhkIfBm0Exists` overwrites `deviceIndex` with the host index (`:1165`), which should stay 0.
   - `addWw` sets `deviceIndex(0)` instead of the MM idx, and uses address 0x84+hostIdx (`:1200-1210`).
   - `addMM` case 1 (`:301-309`) is inverted: the app adds WW_BM-2 when a BM exists; wism adds it when none exists.
8. **Heat pumps** (`DeviceController.java:~1090-1100`).
   - BWL-1 exclusions (3, 4, 8, 9) are ignored.
   - The BWL-1S branch checks `num2 < 12 && num >= 0` (typo; NPE when `num` is null).
9. **Preflight list is hard-coded** (`PreparationController.java:76-84`).
   - It adds 10017 (not used by the app).
   - It lacks the DFB, FHA, CGB-2-75100 and TGB-2 entries.
10. **Parameters = every PTID of the template** (`db/Database.java:190-196`, used at `PreparationController.java:209`).
    - It loads no `device.xml` or `gui.xml`.
    - It applies no Choose/Remove conditions, ExpertOnly, NO_DISPLAY or read-only rules.
    - It exposes mutually exclusive variants (MI03 × 4).
    - On the reference installation this is 340 entities versus ≈158.
11. **Old data (×1000)** (`model/data/parameter/Parameter.java:70`, `converter/Converter.java:34`). Newer devices and templates are missing.
12. **Not computed:** firmware-computed values, AFB mask usage, BM0Master, CfgIdx/HotWaterStorage indices for conditions, the 9024 override, and re-detection on system-config change.

---

## 8. Recommended Rust design

1. **Data.**
   - Ship the decrypted *new* XML (`DATA/`) as build input.
   - In `build.rs`, parse it into compact tables: descriptors, converters, gui view templates, device preload lists, sub_dialogs and dictionary.
2. **Conditions.**
   - At build time, transpile `SRC/LuCon.Common.ConditionService/C_*.cs` into `fn c_NNN(ctx:&Ctx)->bool` using the same regex grammar as the research script `sim.py`. Nullable decimals become `Option<Decimal>` with C#-lifted semantics: any comparison with None is false, except `==`/`!=` null.
   - Version-couple the generated code with the data (both come from the same app release).
   - Fail the build on an unknown token.
3. **Detection.**
   - Port `BusconfigMetaData` (phase A) and `BusconfigInstanceWriter.UpdateBusconfigStep1` (phase C) verbatim, as table-driven code.
   - Unknown `did` → log and skip; do not panic.
   - Key preflight values by `(read_addr, infonumber)`.
4. **Model:**
   ```rust
   struct Device {
       dtid: u32,
       kind: DeviceType,
       idx: u8,
       read: u8,
       write: u8,
       err: Option<u8>,
       cfg_index: Option<i32>,
       hot_water_idx: i32,
       sys_hot_water_idx: i32,
       host: Option<(u32, u8)>,
       fw: Option<i64>,
       afb_mask: u8,
       combined: bool,
       circulation: bool,
   }
   struct Busconfig {
       devices: Vec<Device>,
       bm0_master: bool,
       dfb0: Option<u8>,
       gateway_fw: u32,
       values: HashMap<u64 /*ptid*100000+idx*/, Decimal>,
   }
   ```
5. **Selection.**
   - Step 2 preload → `CreateAllParameters` (choose → exists → remove → sub_dialogs → NoDataPoint) with `user=None`.
   - Writability is computed separately with a non-readonly, non-app user.
6. **I/O.**
   - Read from `read`, write to `write` (BM-2 time-program writes to 0x30).
   - Group by device for 5-infonumber bundles where the template allows it.
   - Push vs poll per ExpertOnly.
7. **HA.** Follow §5: device per (dtid, idx), unique_id `<gw>_<ptid>_<idx>`, translated names and units, expert entities disabled by default.
8. **Lifecycle.** On every system config, compare `ba/sv/sr/did`. On a change, re-run phases A–D and diff the entity set (remove stale discovery).
9. **Tests.**
   - Golden tests from real system configs. The reference installation is in §6; add further installations as logs become available.
   - Cross-check selected PTID sets against the output of the research simulation (`sim.py`).
