# How Smartset 4.0.7 reads values from the ISM7 (tbreq/tbres, push/pull, limits) and what that means for a Rust bridge

> **What this is:** research notes on how the official client subscribes to and reads values
> (bundle format, chunking, push semantics, limits) and a proposed subscription strategy for
> the Rust bridge. Derived from analysing the official WOLF Smartset PC software 4.0.7
> (decompiled) and live traces of a reference installation. Date: 2026-12-03.

## Reference conventions

| Prefix | Points to |
|---|---|
| `SSB/` | decompiled assembly `LuCon.SocketServer.SocketServerBase`, namespace `LuCon.SocketServer.SocketServerBase/` |
| `SSB.C/` | same assembly, namespace `LuCon.SocketServer.SocketServerBase.Consumers/` |
| `ISM/` | assembly `Wolf.SocketServer.ISMInterface` |
| `GWI/` | assembly `LuCon.SocketServer.GatewayInterface` |
| `APP/` | assembly `Smartset` (e.g. `Wolf.WebPortal.WebApi/Startup.cs`, `LuCon.WebPortal.StandaloneService/…`) |
| `PS/` | assembly `LuCon.WebPortal.PortalService`, namespace `LuCon.WebPortal.PortalService/` |
| `W/` | legacy Java wism (`wolf-ism-seven-mqtt`, commit 3bc9938), paths relative to its main Java package |
| `LOG` | legacy-wism TRACE log of the reference installation, 2026-12-03, ~4 h, includes raw tbreq/tbres XML. `LOG:n` = line n in that log file. |

Other assemblies are named in full, e.g. `LuCon.Common.Utilities/XMLTelegramHelper.cs`.

Two markers are used throughout:
- **(inferred)**: derived from how the client code behaves. The gateway firmware itself was not available.
- **(LOG)**: observed in the reference installation's log.

> The raw log contains the gateway credentials in clear text (logon request), so it is not published. This report contains no credentials, network addresses or serial numbers.

---

## 0. TL;DR

1. **The app does not subscribe only the current page.**
   - On connect it subscribes every non-expert, displayable parameter of every visible device as one logical push bundle, **bn 1000** (`SSB/BusconfigWriter.cs:207-208, 801-820`).
   - It splits that bundle into **tbreq chunks of ≤ 20 infonumbers each** (bn 1000, 1001, …).
   - The chunks are sent **strictly sequentially**: the next one goes out only after the tbres for the previous one has arrived (`SSB/BundleQueueWorker.cs:120-206, 355-358, 380-392`).
   - A page bundle (31000, 31100, …) only adds parameters that are not subscribed yet, which is mostly the expert ones.

2. **The 20-entry limit is an app convention, not a hard gateway limit.**
   - (LOG) A single push tbreq with **93 entries** (4300 B) is accepted. Its full initial tbres is **6338 B** and arrives after 15 s (`LOG:32-33`).
   - The plausible hard limit is a **message size of about 10 KB**. The app itself rejects any frame larger than 10240 B (`SSB/GatewayContext.cs:81, 298`).
   - At about 68 B per `irs`, the initial full response reaches 10 KB at **roughly 145–150 entries (inferred)**.
   - The reference installation has about 340 parameters (LOG device counts 66 + 14 + 117 + 79 + 64). Subscribing all of them in one bundle would produce an initial response of about 23 KB. That matches the symptom "long list → nothing at all".

3. **Push only sends changes (LOG).**
   - The gateway checks every entry once per `is` (here 60 s).
   - Per check cycle it sends **one tbres containing only the entries whose value changed**. If nothing changed, it sends **nothing**.
   - Over 4 h only 24 of the 93 entries were ever re-sent: 236 tbres, 3.6 entries on average, intervals of 54–67 s and occasionally ~120 s.
   - Multi-telegram values arrive **partially**: only the changed telegram is sent (`B;18034 in=552` arrived without `553`).
   - Consequence: silence does not mean a value is stale, and the bridge has to cache every part of a multi-telegram value.

4. **Recommendation: push everything, chunked like the app.**
   - Deduplicate entries.
   - Put ≤ 20 units in each tbreq (the app's value; roughly a 1.5 KB response).
   - Keep exactly one request in flight.
   - Give each entry its own `is` (1–3600 s) to create tiers.
   - Run **no** pulls while push is active. The app always does remove-all → pull → re-subscribe.
   - Use remove + re-subscribe as the explicit full refresh.
   - Always send `snr`, and validate parameters first, because with `ae="true"` one bad entry aborts the whole chunk.

---

## 1. Wire format

**Framing:** a 4-byte big-endian length, then a 2-byte big-endian type, then UTF-8 XML (`GWI/XMLDataExchange.cs:37-51`).

Type ordinals (`GWI/EnXmlInterfaceType.cs:3-24`):

| Type | Ordinal |
|---|---|
| TgrBundleRequest | **4** |
| TgrBundleResponse | **5** |
| SystemconfigRequest | 2 |
| DirectLogonRequest | 8 |
| KeepAlive | 15 |

The app uses empty namespaces and writes an XML declaration. Legacy wism sends no declaration, and the gateway accepts that (`LOG:17`).

### 1.1 `tbreq` (`ISM/TelegrBundleRequest.cs:8-54`)

| Attribute / child | Meaning |
|---|---|
| `bn` | Bundle/chunk id (int as string). Logical bundles are multiples of 100; their chunks are base+0, base+1, … (§2.4) |
| `gw` | Gateway id. The PC app sends the **local DB id**, normally `1` (`APP/LuCon.WebPortal.StandaloneService/NetworkConnector.cs:141-145`). The gateway echoes it and the app checks the echo (`SSB/ResponseHandler.cs:152-165`). Legacy wism sends `1`, which works (LOG). |
| `ae` | AbortOnError. Always serialized. **The app sets `true` for every pull, push and write** (`SSB/BundleQueueWorker.cs:386, 401, 425`). `remove` and the fault-message push leave it `false`. |
| `ty` | `pull` / `push` / `write` / `remove` / `clear` (`ISM/TelegrBundleType.cs:3-10`). `clear` is never used. |
| `<ird>` | Infonumber read (`ISM/InfonumberRead.cs`) |
| `<iwr>` / `<iwrx>` | Infonumber write / 5-infonumber write |
| `<mrd>` / `<mwr>` | Modbus read/write (`fc`, `adr`, `count`, `is` / `db`) |
| `<s03f1rd>` / `<s03f3wr>` | Time-program read/write (`hp`, `ty`, `hk`, `d`, `db`) |
| `<erd>` | Error-state read: `se`, `li` = comma-separated error-state bus addresses |

**`<ird>` attributes.** Base-class attributes come first (`ISM/RequestEntryBase.cs:8-12`, `ISM/InfonumberRead.cs:9-46`).

- **`se`** is a sequence tag that the gateway echoes back. Its first letter is a type marker, which the client uses to map the response back to parameters (§3). The markers are defined in `GWI/EntrySequenceType.cs:7-19`:

  | Marker | Meaning |
  |---|---|
  | `A` | ONE2ONE |
  | `B` | ONE2MANY |
  | `C` | MANY2ONE (multi-telegram) |
  | `D` | time program |
  | `E` | FIVE_INFONUMBER_SERVICE |
  | `F` | Modbus block |

- **`ba`** is the **read** bus address. The app writes it as `0x` + uppercase hex without leading zeros (`0x8`, `0x35`). The gateway also accepts other spellings, for example legacy wism's `dl="0x0"` (LOG).
- **`in`** is an `int[]`, serialized **space-separated**. It holds 1 number normally and 5 for `E`.
- **`is`** is the **eBus sampling interval in seconds** for this entry.
  - Default 60 (`ISM/InfonumberRead.cs:18-33`, `SSB/Parameter.cs:30`, `APP/Wolf.WebPortal.WebApi/Startup.cs:209`).
  - Datalog uses 1–60 s; long-term datalog users get up to 3600 s (`PS/DatalogServiceSettings.cs:17-19`).
  - (LOG) With `is=60` the gateway checks every ~60 s and reports changes.
- **`snr`** is the service read number. It is only emitted when the converter has a `ServiceReadNumber` (`ISM/InfonumberRead.cs:43-46`), as a decimal string (`ISM/ConverterTemplateConfig.cs:147-150`).
  - In converter.xml this applies only to **CWL (23xxx, 72×) and CWL_2 (39xxx, 70×)**, with values 4022 and 4050.
  - Write acknowledgements report `snr="5023"` as the default write service (LOG, `iac`).

**Push chunk as the app builds it** (bn 1000, CGB-2 at 0x8, BM-2 at 0x35):

```xml
<?xml version="1.0" encoding="utf-8"?>
<tbreq bn="1000" gw="1" ae="true" ty="push">
  <ird se="A;17" ba="0x8" in="2751" is="60" />
  <ird se="B;18;19;20;21" ba="0x8" in="370" is="60" />   <!-- 4 bit parameters share in=370: one entry -->
  <ird se="C;22;552;553" ba="0x8" in="552" is="60" />    <!-- 32-bit: 2 telegrams, sorted, same se -->
  <ird se="C;22;552;553" ba="0x8" in="553" is="60" />
  <ird se="E;31;32;33;34;35" ba="0x35" in="10001 10002 10003 10004 10005" is="60" />  <!-- counts as 5 -->
  <ird se="A;40" ba="0x2C" in="14" is="60" snr="4022" />  <!-- CWL: service read number -->
</tbreq>
```

The `B;` form with several indices is what the factory produces. On the response side, ONE2MANY is fanned out through `_mappingIxsWithSameAddress` (§3).

**Remove** (`SSB/BundleQueueWorker.cs:752-761`, template in `LuCon.Common.Utilities/XMLTelegramHelper.cs:15`):

```xml
<tbreq bn="1000" gw="1" ae="false" ty="remove" />
```

The app sends only the **base id**, even when the logical bundle has chunks 1000…1014. Two things suggest the gateway removes the whole `bn/100` group **(inferred — verify on device)**:
- an unused helper computes `x/100*100` (`SSB/BundleQueueWorker.cs:366-369`);
- logical ids are spaced by 100 (`PS/GuiServiceCommonImpl.cs:53-71`: standalone starts at 31000, +100 per tab).

**Fault messages** (`SSB/BusconfigWriter.cs:380-405`). This request is written directly, bypassing the queue:

```xml
<tbreq bn="3" gw="1" ae="false" ty="push"><erd se="3" li="0x8,0x35" /></tbreq>
```

### 1.2 `tbres` (`ISM/TelegrBundleResponse.cs:10-271`)

Real example (`LOG:33`, shortened):

```xml
<tbres bn="9314" gw="1" st="OK" ts="2026-12-03T16:15:47" emsg="">
  <irs se="A;18034" ba="0x8" in="553" dl="0x1" dh="0x0" st="OK"/>
  <irs se="B;18034" ba="0x8" in="552" dl="0x2F" dh="0x6F" st="OK"/>
  …
</tbres>
```

**Child elements:**

| Element | Content |
|---|---|
| `irs` | read result |
| `iac` | write ack: `in`, `dl`, `dh`, `snr`, `st` |
| `mrs` / `mac` | Modbus read / write ack |
| `sac` | — |
| `ers` | fault: `se`, `ba`, `index`, `code`, `start`, `stop`, `active` |
| `s03f2rs` | time-program read (note the element name) |
| `s03f3ac` | — |

**Value:** `dh<<8 | dl` (`ISM/InfonumberReadResponse.cs:33-43`). `se`, `ba` and `in` are echoed verbatim.

**State codes:** `OK`, `TO` (timeout), `BU` (busy), `ER` (error), both on the tbres and on each entry (`LuCon.Common.Declarations/TelegrResponseState.cs:3-9`).
- The app maps BU to Error, and any non-OK state sets the value to null (`SSB/ParameterStore.cs:420-463`).
- In LOG, all 239 tbres and all 851 entries are `OK`.

**Flow control:** the app **ignores tbres `st`/`emsg`**.
- Any tbres whose `bn` equals the chunk in flight commits that chunk.
- Every tbres updates the value store (`SSB/BundleQueueWorker.cs:371-378`).
- `bn == 3` goes to the fault handler (`SSB/ResponseHandler.cs:112-119`).

**`ts`** is the gateway's local clock. In LOG it is about 56 min ahead of UTC (CET minus 3.5 min). Do not use it as the receive time.

---

## 2. Limits, chunking, concurrency

### 2.1 Constants and observations

| Item | Value | Source |
|---|---|---|
| Max entries per tbreq (`MaxBundleSize`) | **20** (app convention) | `LuCon.Common.Utilities/XMLTelegramHelper.cs:7`, `SSB/TelegrBundleRequestFactorySettings.cs:13`, set explicitly in `APP/Wolf.WebPortal.WebApi/Startup.cs:148` |
| Weight of an `E` entry | 5 | `SSB/TelegrBundleRequestFactory.cs:471` (read), `:300, :308` (write) |
| Max time-program reads per tbreq | 7 | `Startup.cs:149`, `SSB/TelegrBundleRequestFactory.cs:752-765` |
| Modbus response estimate cap | 2580 B (110 header + 80 per row + data) | `SSB/TelegrBundleRequestFactorySettings.cs:17`, `SSB/TelegrBundleRequestHelper.cs:9-38` |
| Modbus write hex cap | 1500 chars | `TelegrBundleRequestFactorySettings.cs:19` |
| Max frame the app accepts | **10240 B** | `SSB/GatewayContext.cs:81, 298` |
| 5-infonumber service min. firmware (major of `SoftwareVersion`) | 250 (write 313) | `Startup.cs:145-147`, `SSB/GatewayContext.cs:226-235` |
| Response timeout per chunk | 4 min standalone (1 min default), then disconnect | `Startup.cs:139-142`, `SSB/BundleQueueWorkerSettings.cs:7`, `SSB/GatewayContext.cs:232-235` |
| Queue wait (semaphore) | 10 min | `SSB/BundleQueueWorker.cs:776` |
| Default `is` | 60 s (datalog 1–60, long-term up to 3600) | `ISM/InfonumberRead.cs:25`, `Startup.cs:209`, `PS/DatalogServiceSettings.cs:17-19` |
| **Observed: one push with 93 entries** | accepted. Request 4300 B. Initial tbres 6338 B (~68 B per `irs`) after **15.2 s** (~6 reads/s). Then one change tbres every ~60 s. | **LOG:32-33** and the following series |
| **Observed: pull with 14 entries** | request 716 B, response 1033 B after 4.9 s | **LOG:17-18** |

The installation directory has no tunables: `appsettings.json` is `{}`, and `system-config/*.dat` are encrypted templates.

**Firmware note (LOG, direct-logon-response):** the reference installation uses a **WOLF Link** (`type=Link`, `ism-softwareversion` 4.50, hardware `linkr-0`). The systemconfig reports `softwareVersion="450"`.
- The app stores the logon string "4.50" and takes its major with `Split('.')[0]`, which gives 4 < 250 (`SSB/GatewayContext.cs:226-231`, `APP/LuCon.WebPortal.StandaloneService/NetworkConnector.cs:142`).
- So over a direct LAN connection the PC app most likely **never uses E grouping** **(inferred)**.

### 2.2 How the app builds chunks (`SSB/TelegrBundleRequestFactory.cs:358-495`)

1. **Deduplicate by address.** The key is `(readBA, snr, sorted infonumber[])` (`SSB/InfonumberAddress.cs`).
   - One parameter → `A;ix`.
   - Several parameters on one infonumber (bit fields) → `B;ix1;ix2…`.
   - A multi-telegram parameter → N × `ird` with the same `C;ix;in1;in2…`, telegram numbers **sorted ascending** (`ISM/ConverterTemplateConfig.cs:151-154`).

2. **5-infonumber grouping** (push and ReadAll only, never user pulls).
   - Applies only when the device template has `EnableEBus5InfoNumberTelegram` **and** firmware ≥ 250.
   - Templates with the flag (from legacy wism's device.xml): 18000 CGB_2, 20000 MGK_2, 21000 TOB, 22000 BM_2, 24000 BWL_1S, 25000 FGB, 27000 CHA, 28000 COB_2, 34000–37000 BM_2 modules, 38000.
   - Entries are grouped per (ba, snr), sorted by `is` then by infonumber, and packed 5 at a time into one `ird in="a b c d e" se="E;…"`. Leftovers become normal entries (`:402-463`).
   - The response enumerator throws if a response `se` starts with `E` (`SSB/TelegrBundleResponseEnumerator.cs:86-89`). So the gateway must answer with 5 ordinary `irs` **(inferred)**.

3. **Fill chunks** to ≤ 20 units, with E counting as 5 and a multi-telegram group added atomically (`:469-477`). Each chunk gets `bn = base, base+1, …` and `ae=true` (`SSB/BundleQueueWorker.cs:380-392`).

4. **`is` per entry** is the minimum of the parameter's `SamplingRateSec` (60) and its datalog rate (`:742-750`).

### 2.3 Sending: one chunk in flight, strictly sequential

- There is a bounded channel with capacity 1 and a single writer loop (`SSB/BundleQueueWorker.cs:327-358`).
- The next chunk is written only after the tbres with **the same bn** arrives (`CommitChunkSendNext`, `:165-206`).
- Every bus operation goes through `SemaphoreSlim(1,1)` (`:763-828`). The only exception is the fault `erd`.
- A push subscription immediately produces a **full response for its chunk**, and the app waits for it. Confirmed by LOG: the first tbres contained 93 of 93 entries.

### 2.4 Bundle ids in the app

| bn | Type | Content | Source |
|---|---|---|---|
| 1, 2, … | pull | bus-config infonumbers (device detection) | `SSB/BusconfigWriter.cs:101` |
| 10, 11, … | pull | "Preload" (serial number, firmware, …) | `:130` |
| 3 | push | fault messages (`erd`) | `:380-405` |
| **1000, 1001, …** | **push** | **all `SubscribeOnConnect` parameters:** non-expert, displayable, plus schema PTIDs | `:207-208, 801-820`, `SSB/BundleQueueWorker.cs:552-573` |
| 600, … | push | Modbus block devices | `SSB/BundleQueueWorker.cs:394-417` |
| 300, … | push | datalog parameters not already subscribed | `SSB/BusconfigWriter.cs:217`, `SSB.C/ChangeDatalogSubscriptionConsumer.cs:62-78` |
| 700, … | push | maintenance parameters | `SSB/BusconfigWriter.cs:223` |
| 31000 + 100·k | push | GUI tab (only parameters not yet subscribed) | `PS/GuiServiceCommonImpl.cs:53-71`, `PS/ParameterServiceImpl.cs:113-133` |
| page + 99 | write | parameter writes | `PS/ParameterServiceImpl.cs:232` |
| 200, … | pull | ReadAll (system snapshot) | `SSB/BundleQueueWorker.cs:882-903`, `PS/SystemServiceImpl.cs:1179-1207` |
| 5000, … | pull | RecurringPull of expert parameters, **portal server only** (not registered in the PC app's `Startup.cs`) | `SSB/RecurringPullBundleWorker.cs`, `SSB/BundleQueueWorker.cs:542-550` |

So the app runs **several push bundles in parallel**: 3, 1000…, 700, often 300 and 600, plus page and sub-bundles, each chunked to ≤ 20. **Parallel push bundles are normal; parallel in-flight requests are not.**

**Scale.** Upper bounds of unique GUI parameters per device template in legacy wism's gui.xml:

| Template | Parameters |
|---|---|
| CGB_2 | 79 |
| BM_2 | 66 |
| MK_BM_2 | 117 |
| WW_BM_2 | 44 |
| CWL | 74 |
| CHA | 142 |

The reference installation has 340 in total. That means about 150–400 infonumbers per installation, or **8–20 chunks of 20**.

### 2.5 Pull/push interplay

- **Every pull is wrapped as remove-all-push → pull → re-subscribe-all.** See `PullBundleAsync` (`SSB/BundleQueueWorker.cs:433-453`), ReadAll (`:882-903`) and async writes (`:830-860`).
- Awaited writes run **without** removing push subscriptions. LOG confirms this works: writes at `LOG:342` and `LOG:2360` were sent while bn 9314 was active, the `iac` came back `st=OK`, and push continued.
- Re-subscribing re-sends every chunk, each waiting for its tbres (`:519-540`), and so delivers **all current values**. This is the app's refresh mechanism.
- Changing the datalog rate goes through `ReCreatePushBundlesAsync`: remove all, rebuild with the new `is`, subscribe again (`:473-487`). So `is` is fixed for the lifetime of a subscription.
- Extending an already-subscribed logical bundle is "currently not supported" (`:684-687`). Instead, extra chunks get the next bn inside the same hundred (`:743-750, 656-658`).

### 2.6 ReadAll / RecurringPull

**ReadAll** reads `SubscribeOnConnect ∪ RecurringPull` (`SSB/ParameterStore.cs:472-475`):
1. Remove all push bundles.
2. Pull sequentially in chunks of 20, starting at bn 200.
3. Re-subscribe.

**RecurringPullBundleWorker** (server only; `SSB/RecurringPullBundleWorker.cs:26-172`, `…Settings.cs:8-14`, `SSB/BundleQueueWorker.cs:188-193, 218-311`):
- Runs at configured daily start times for `PullPhaseDuration` (default 1 h, at least 30 min).
- Per gateway chunk: `MinChunkDuration` 2 min, `SleepBetweenPullAttempts` 5 min (at least 1 min).
- It is suspended while a user session is active and resumes at the interrupted chunk.

---

## 3. Multi-telegram parameters, deduplication, addressing

### Multi-telegram parameters

- On the wire: N × `ird` with the same `se "C;ix;in1;…"`, telegram numbers sorted.
- The enumerator joins adjacent response entries that share an `se`. The value is OK only if all parts are OK (`SSB/TelegrBundleResponseEnumerator.cs:90-100, 136-162`, `SSB/ResponseEntryJoinedTelegrams.cs:23-58`).
- **LOG:** with legacy wism's `A;`/`B;` tagging, a change push contains **only the changed telegram**. `in=552` was pushed 4× in 4 h, never together with `553`.
- If only one part arrives, the app's joiner fills the missing part with zeros and logs "Missing AddValue". Either the gateway sends `C` groups complete **(inferred, unverified)**, or the app has a bug here.
- **Rust:** cache each part and recombine.

### Deduplication

The app deduplicates at three levels:
1. **Within a request** (§2.2).
2. **Across bundles:** `FilterParametersForSubscription` (`SSB/ParameterStore.cs:501-535`, used in `SSB/BundleQueueWorker.cs:678-681`).
3. **On the response:** a value is fanned out to every parameter with the same address (`SSB/ParameterStore.cs:552-620, 330-351`).

When a bundle is removed, other bundles re-subscribe the parameters they had skipped because of it (`SSB/BundleQueueWorker.cs:640-660`).

### Addressing

- **Read** `ba` comes from the systemconfig field `busDevice.Ba` (`SSB/BusconfigWriter.cs:311`).
- **Write** and **error-state** `ba` come from `BusconfigMetaData.GetDeviceInfo` (`:349-360`).
- Time programs use `GetWriteAddressBM_2` (`:808-816`).
- Parameter identity is `(ptid, deviceIndex)`. Several instances of one template are separate parameters with their own `ba` (`SSB/ParameterStore.cs:96-108`).

Address examples from `Wolf.Common.BusconfigInterface/BusconfigMetaData.cs:86-198`:

| Device | Read | Write |
|---|---|---|
| Heating module 1…5 | 0x8, 0x18, 0x38, 0x78, 0xF8 | 0x3, 0x13, 0x33, 0x73, 0xF3 |
| BM-2 instances | 0x35, 0x75, 0xF5, 0x1C, … | 0x30, 0x70, 0xF0, 0x17, … |
| MM | 0x51, 0x52 | same as read |
| KM | 0x15 | 0x10 |
| ISM | 0x00 | — |

### Selecting the parameter set

- For each visible device, the app takes the GUI references and filters them by `ChooseCondition`/`RemoveCondition` against the bus-config values.
- Non-expert parameters and schema PTIDs get `SubscribeOnConnect`; expert parameters get `RecurringPull`.
- `NO_DISPLAY`, GatewayCall and `NullConverter` parameters are never read (`SSB/BusconfigWriter.cs:692-820`).
- The app **drops the connection and rebuilds** in two cases (`SSB/ParameterStore.cs:207-215`, `SSB/ResponseHandler.cs:83-99, 127-130`):
  - a value with ServerRemoveCondition dependents changes;
  - a systemconfig arrives that differs from the known one.

---

## 4. Push semantics (confirmed by LOG)

- **Initial response:** the full set of entries in the chunk (`LOG:33`, 93/93).
- **After that:** one tbres per check cycle (~`is`) with **only the changed entries**.
  - Intervals in LOG: 54–67 s, with a few 116–121 s gaps. Those gaps are cycles without any change, in which **no tbres** was sent.
  - Only 24 of 93 entries were ever re-sent. Exhaust, flow, return and outdoor temperatures changed most often; settings never did.
  - There is no periodic full refresh.
- **Writes show up in the next push.** Example: `36051` was written at 15:30:00 (`LOG:342`) and appeared in the push cycle at 15:30:31.
- **No refresh command exists.** Remove + re-subscribe is the full refresh. The app does exactly that around every pull and on datalog rate changes.
- **Hysteresis** exists in the templates but is not serialized (`ISM/InfonumberRead.cs:12-13`). How the gateway decides "changed" is unknown; raw value inequality is plausible **(inferred)**.
- **After reconnect**, all subscriptions are gone (`SSB/BundleQueueWorker.cs:313-325`), and the app rebuilds everything starting from discovery.

---

## 5. Legacy wism vs. the app, and the cause of "long list → nothing"

At @3bc9938 the subscription logic is the same as in earlier versions. The recent commits changed logging, connection handling and writes.

| Aspect | App | Legacy wism |
|---|---|---|
| Entries per tbreq | ≤ 20 units, chunks bn+0, +1, … | **Everything in one tbreq** (`W/ismseven/TelegramService.java:92-103, 207-232`; `W/controller/PushController.java:96-100`). Reference installation: 93 entries / 4300 B (`LOG:32`) |
| (ba, in) dedupe | yes (A/B/C) and across bundles | no. Bit parameters sharing an `in` (e.g. ctIds 10012–10015 → in=370) produce identical `ird`s. The reference installation's 93 entries happen to contain no duplicates (`LOG:32`). |
| Serialization | one request in flight, waits for tbres | `remove` and `push` are sent back-to-back without waiting (`W/controller/PushController.java:75-76` → `:96-100`). bn is random 0…32767 (`W/ismseven/Ism7ClientImpl.java:119-138`). |
| `ae` | true, but only for validated parameters and ≤ 20 per chunk | true for everything (`W/ismseven/TelegramService.java:94`) |
| `snr` | sent when present | **never**. `InfoNumberRead` has no `snr` field (`W/ismseven/telegram/InfoNumberRead.java:20-29`). Affects CWL/CWL_2 (142 converters). |
| `se` | type marker + index | `A;ptId`, `B;ptId`, … used as a per-telegram counter (`W/ismseven/TelegramService.java:62-63, 217-218`). Letters from C onward would collide with the app's markers (E = 5-infonumber); only A/B occur in practice. |
| Parameter validity | GUI conditions vs. bus config | none |
| Device instances | (ptid, deviceIndex) | device = `ctId/1000*1000` (`W/db/DeviceDatabase.java:36`; response mapping `W/model/telegram/InfoNumberReadResponse.java:47`). A second MM or heating circuit cannot be addressed. |
| Pull during push | never (remove → pull → re-subscribe) | combined by the user |
| tbres `st` / `emsg` | ignored for flow control; entries mapped per state | ignored. Only `irs` is parsed (`W/ismseven/TelegramService.java:137-195`), so an error tbres without `irs` looks like "nothing". |
| Misc | — | `W/controller/PushController.java:84` uses `break` instead of `continue`, so all ctIds after the first unknown device are silently dropped. |

**Likely root causes, revised with LOG evidence:**

1. **Total size of the single bundle.**
   - "More than 20 entries" alone is **not** the cause: 93 entries work (LOG).
   - The binding limit is most likely the **initial full response**. At ~68 B per entry it crosses ~10 KB at about **145–150 entries**. 10 KB is the largest frame Wolf's own client accepts (`SSB/GatewayContext.cs:81, 298`). Past that point the gateway sends nothing, or the frame is lost **(inferred)**. The request side would only reach 10 KB at about 220 entries.
   - Subscribing all ~340 parameters of the reference installation in one bundle means a ~23 KB response, which matches "nothing at all". "Dropping values until it works" lands below the threshold.
   - Quick test: N = 130 / 150 / 170 entries in one push.
2. **`ae="true"` poisoning.** A single entry the bus cannot answer aborts the bundle. Typical sources:
   - a parameter not valid in this configuration (no condition filtering);
   - a second device instance sent to the wrong `ba`;
   - CWL without `snr`.

   The longer the list, the more likely it contains one. With the app's chunking only one ≤ 20 chunk is lost **(inferred)**.
3. **Long sweeps.** The initial read of N entries takes about N/6 s (LOG: 93 in 15.2 s). 300 entries would take about 50 s, close to `is=60` **(inferred: the gateway may fall behind or time out)**.
4. **Pipelining.** Remove and push sent without waiting, or a pull issued while push is active, may be dropped while the gateway is busy **(inferred)**. The app never does either.
5. **Invisible errors.** Legacy wism discards tbres `st`/`emsg`, so a `BU`/`ER`/`TO` response looks like silence.

---

## 6. Proposed strategy for the Rust bridge ("all values, always current")

### Discovery (once per connection)

1. Logon → ism-config → read-systemconfig.
2. Build devices.
   - Read `ba` comes from systemconfig.
   - Write and error-state `ba` come from the `BusconfigMetaData` tables.
   - Identity is (template, index).
3. Pull the bus-config and preload infonumbers in chunks of 20 (bn 1…, 10…).
4. Collect candidates: the GUI references per device instance, filtered by ChooseCondition/RemoveCondition. As a first iteration, all converters that are not NO_DISPLAY, GatewayCall or Null. Identity is `(ptid, deviceIndex)`.
5. **Validation pass.**
   - Pull all candidates in chunks of 20 with `ae="true"`.
   - If a chunk fails (non-OK tbres, missing `irs`, or timeout), **bisect** it (10/10 → 5/5 → …) and mark the entries that return TO/ER as unsupported.
   - Cache the result per (template, software number/revision).
   - Log `st`/`emsg` of every tbres.
   - Optional: test `ae="false"`. If it returns per-entry states, use it only for probing.

### Subscription

6. **Deduplicate like the app.**
   - Key `(ba, snr, sorted in[])`.
   - `A;id` or `B;id1;id2…` for one or several parameters on one address.
   - Multi-telegram: N adjacent `ird` with `C;id;in1;in2`.
   - Always set `snr`.
   - Store multi-telegram parts **individually** and recombine them, because change pushes may carry only one part.
   - Leave E grouping (5-infonumber) off for now. Over LAN the PC app effectively doesn't use it either (§2.1 firmware note).
7. **Chunk at 20 units.**
   - That is the app's value, about 1.5 KB per response and far from the ~10 KB risk. 93 per chunk also works, so 20–40 is a safe range.
   - Use logical bundles with hundred-bases and ≤ 99 chunks each.
   - Keep **exactly one tbreq in flight**: wait for the tbres with the same bn (timeout 60 s; e.g. reconnect after 2 misses), then send the next.
8. **Tiers via `is`.** Mixed values inside one chunk are allowed. Use one logical bundle per tier so each tier can be re-subscribed on its own.

   | Tier | `is` | Content |
   |---|---|---|
   | Fast | 30–60 s | ~20–40 live values: flow/return/DHW/outdoor/exhaust temperature, burner/flame, modulation, pumps, pressure, flow rate, current operating mode |
   | Normal | 60–300 s | other display values |
   | Slow | 900–3600 s | settings, counters/statistics, serial/firmware, expert values |

   **Bus budget:** measured capacity is ~6 reads/s (LOG). Keep Σ(entries / is) well below that, e.g. ≤ 2 reads/s. For the reference installation (340 parameters): 40 @ 30 s + 100 @ 120 s + 200 @ 1800 s ≈ 1.4 reads/s. For comparison, the app runs all non-expert values at 60 s.
9. **Fault messages:** `push bn=3`, `<erd se="3" li="<error-state ba list>">`.
10. **No periodic pulls alongside push.**
    - "Update now" (e.g. an HA refresh): remove the affected logical bundle and subscribe it again. The initial push returns fresh values.
    - Safety net: re-subscribe each tier sequentially every 6–24 h.
    - If a pull is unavoidable, do what the app does: remove all → pull (≤ 20 per chunk) → re-subscribe.

### Writes

11. Use `ty="write"`, `iwr` to the device's **write** `ba`, and `snr` = ServiceWriteNumber if present. Send it through the same single-flight queue.
    - Push may stay active (LOG: OK).
    - Set the value optimistically from the `iac`; the next push confirms it.

### Liveness and topology

12. **Liveness.** Silence is normal because only changes are pushed, so do not mark values stale.
    - Monitor the subscription itself instead: fast-changing values (temperatures change almost every minute in LOG) and keep-alive replies.
    - With no tbres for more than 3 × max(fast `is`), re-subscribe the fast tier.
    - Expose `last_update` per value only as an attribute.
13. **Topology changes.** Re-run discovery when:
    - an unsolicited systemconfig differs from the known one;
    - a ServerRemoveCondition-relevant value changes (as the app does);
    - after every reconnect.

### Experiments to close the remaining inferences

Each is cheap and needs one connection.

| | Experiment | Question |
|---|---|---|
| (a) | Push sizes 130 / 150 / 170 in one tbreq | Where does the frame-size limit actually sit? |
| (b) | Remove with the base bn | Do chunks base+1… stop as well? |
| (c) | `C;`-tagged multi-telegram entries | Do change pushes then contain all parts? |
| (d) | Pull while push is active | Ignored, BU, or OK? |
| (e) | `ae="false"` with one invalid entry | Partial response? |
| (f) | E grouping on a Link 4.50 | What does the response look like? |
