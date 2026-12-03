# ISM7 connection lifecycle & wire protocol (WOLF Smartset PC 4.0.7 vs. legacy wism)

> **What this is:** research notes on how the official client talks to the ISM7 / WOLF Link
> gateway (transport, TLS, framing, session messages, bundles, keep-alive, disconnect and
> reconnect), compared with the legacy Java implementation of wism.
> Derived from analysing the official WOLF Smartset PC software 4.0.7 (decompiled) and live
> traces of a reference installation. Date: 2026-12-03.

Sources:
- `C#:` = the decompiled official client (Smartset 4.0.7, .NET 6.0.13 according to its `Smartset.runtimeconfig.json`). Paths are relative to the decompiled assemblies.
- `wism:` = the legacy Java wism (`wolf-ism-seven-mqtt`), commit `3bc9938` (2026-02-26, the version deployed at the reference installation). Paths are relative to its main Java package. An earlier draft of this report used the older commit `964a3c2`; §7/§8 have been re-verified against `3bc9938`.
- Reference logs: a legacy-wism TRACE log of the reference installation (JSON lines, 2026-12-03 15:19–19:22 UTC, raw XML) → §10. The log itself is not published because it contains the gateway credentials.

Everything is read from code unless marked **(inferred)**.

---

## 0. TL;DR

1. **The official app has no logoff or "close session" message.** Its disconnect is `SslStream.Close()` + `TcpClient.Close()` and nothing else. It does **not** remove push subscriptions before closing, and on app exit (tray menu "Beenden", i.e. "Exit") it does **not** disconnect at all; the process just exits. So "missing logoff" can't be what locks up the ISM7. The gateway has to live with abrupt TCP closes, because the vendor app does exactly that.
2. **The official app never reconnects by itself.** If a connection is lost, the gateway is marked offline and the user has to click Connect again. That gives no backoff to copy, and it also means the ISM7 has never had to cope with an automatic reconnect loop.
3. **The official app is strictly serialised and conservative:** one `tbreq` chunk in flight at a time, at most **20 entries per `tbreq`** (7 for `s03f1rd`), a 4 min response timeout, push bundles removed before every pull or write and re-subscribed afterwards, keep-alive only after 30 s of silence, and the connection dropped after 240 s of silence.
4. **wism (deployed `3bc9938`) still differs in ways that can plausibly wedge the gateway** (details in §8). Since `964a3c2` it has a double-reconnect guard, 30 s → 10 min exponential backoff, a backoff-aware health check, and frame-length guards. What remains:
   - **Autoheal undoes the backoff.** The health check reports DOWN from the 3rd failed attempt (about 90 s after the first failure) and autoheal restarts the container a few minutes later. The fresh process connects **immediately** with the backoff reset to 0.
   - **Logon `state` is ignored**, and the backoff counter resets on TLS connect rather than on a successful logon.
   - The push subscription is still **one unchunked `tbreq` (93 `ird` in the reference log)**. Requests are still pipelined, and there is no response timeout.
   - On an invalid frame length it now **resynchronises on garbage** instead of closing.
5. **The reference installation's logs (§10) show one connection, stable for about 4 h**, with every response `OK`. The lockup scenario is not in the captured window, so the reconnect hypotheses can't be confirmed or refuted from these logs. They do show that the reference gateway is a **WOLF Link (fw 4.50)** that keeps its **cloud portal connection** (`connect-portal=true`) alongside the LAN session, and that it accepted the 93-entry push bundle (answered in 15 s, 6.3 KB response).

---

## 1. Transport & TLS

| Item | Official app | Ref |
|---|---|---|
| Discovery | UDP broadcast `"Discovery: Who is out there?"` (ASCII) to `255.255.255.255:30303`. Reply is TLV-ish (MacAddress, MacType, HostName, IPv4…). MacType ending in `-A` → port **9092**, otherwise **9091** | `C#:Smartset/LuCon.WebPortal.StandaloneService/TcpIpDiscoverer.cs:31,128-132,179-183` |
| Manual IP | `ISMVersion.V1` → 9091, otherwise 9092 | `StandaloneServiceCommonImpl.cs:119` |
| Address family | IPv4 only (last A record) | `NetworkConnector.cs:49-66` |
| TCP connect timeout | 15 000 ms (`Task.WhenAny`; the losing task is not cancelled) | `NetworkConnector.cs:71-76`, `Startup.cs:124-127` |
| Port 9091 (ISM7 V1) | `SslProtocols.Ssl3`, **no client cert**, accepts any server cert | `SslStreamHandler.cs:23-52,95-112` |
| **Port 9092** | **`SslProtocols.Tls12` only**, client cert required (`IsMutuallyAuthenticated` checked) | `SslStreamHandler.cs:63-93` |
| SNI / target host | `"ism7.server"` (passed as `targetHost`, so SChannel sends SNI and checks the name **(inferred)**) | `StandaloneServiceCommonImpl.cs:171` |
| TLS handshake timeout | `AuthenticateTimeoutMs = TcpClientConnectTimeoutMs` = 15 000 ms (default 5000 if 0) | `StandaloneServiceCommonImpl.cs:172`, `SslStreamHandler.cs:66-78` |
| Revocation | off (`checkCertificateRevocation:false`, `X509RevocationMode.NoCheck`) | `SslStreamHandler.cs:73,122` |
| Server cert validation (9092) | Accepted if `None`. If the **only** error is `RemoteCertificateChainErrors`, it rebuilds the chain with the embedded root `LuCon Root CA (direct)` in ExtraStore (`AllowUnknownCertificateAuthority`) and accepts if that root's thumbprint is in the chain. Name mismatch or expiry → reject. The UI error text tells the user to "check the clock", so validity dates are enforced. | `SslStreamHandler.cs:114-156` |
| Embedded root CA | Resource `Wolf.WebPortal.StandaloneAppStarter.Resources.lucon_root_ca_direct.cer`: `CN=LuCon Root CA (direct)`, self-signed, 2015-04-13 → 2035-04-13, SHA-256 `A9:F0:BB:71:37:A0:47:02:8D:01:6B:FE:AD:7A:40:B2:E4:35:9A:85:7F:55:EF:ED:39:91:92:AD:8C:04:FB:89` | `SslStreamHandler.cs:158-188` |
| Client cert | PKCS#12 hard-coded as a 2556-byte array. `CN=pcapp-client-2017`, issuer `LuCon Root CA (direct)`, 2017-06-19 → 2037-06-19, EKU clientAuth, SHA-256 `41:58:2E:02:…:A6:41:6D`. The PFX password is obfuscated in code (simple byte arithmetic in `LoadClientCertificate4TLSConnection`) and can be derived from it. It is deliberately not reproduced here | `SslStreamHandler.cs:201-478` |
| Cipher suite | Not pinned in C# (SChannel negotiates). wism's comment says the ISM7 only offers `TLS_RSA_WITH_AES_256_CBC_SHA256` | `wism:ismseven/Ism7Connection.java:125-127,265-282` |

**wism TLS:** uses the **same client cert** (`ism7.p12`, re-exported with its own password; fingerprint identical, verified with openssl). It has `trustAll=true`, no hostname check, **no SNI** (it connects to an IP literal, so the JDK sends no SNI), TLS 1.2 only, cipher `TLS_RSA_WITH_AES_256_CBC_SHA256`, TCP keepalive on, connect timeout 20 s (`Ism7Connection.java:118-132`).

**Rust note:** rustls does **not** implement static-RSA key exchange or CBC suites, so it cannot talk to an ISM7 that only offers `TLS_RSA_WITH_AES_256_CBC_SHA256`. Use `openssl`/`native-tls` (or `tokio-openssl`), set `SSL_OP_NO_TLSv1_3`, use cipher list `AES256-SHA256`, send SNI `ism7.server`, and verify against the embedded LuCon root (fall back to no-verify only as an option). **(inferred)**

---

## 2. Framing

```
+--------------------+----------------+---------------------------+
| int32 BE: len      | int16 BE: type | payload (len bytes)       |
| (payload only,     |                | UTF-8 XML, or binary for  |
|  header excluded)  |                | KeepAlive                 |
+--------------------+----------------+---------------------------+
   bytes 0..3            bytes 4..5       bytes 6..6+len-1
```
- Writer: `C#:LuCon.SocketServer.GatewayInterface/…/XMLDataExchange.cs:37-51` (XML), `DataExchange.cs:14-39` (raw/keep-alive).
- Reader (async): reads 6 header bytes, loops until complete, then loops until `len` payload bytes have arrived. Partial reads are handled. **`len > 10240` → exception → connection closed.** The receive buffer is 10240 bytes in total and the payload is read at offset 6, so the real maximum payload is about 10234 bytes. `C#:…/SocketServerBase/GatewayContext.cs:81,270-341`, `Defines.cs:7`.
- The logon response is read synchronously with **single `Read()` calls and no loop** (`XMLDataExchange.cs:82-96`), so the vendor app has a latent partial-read bug here too. Stream Read/WriteTimeout is 60 s (`GatewayContext.cs:173-177,199-200`).
- XML is produced by `XmlSerializer` → `XmlWriter.Create(stream)` with default settings. That gives `<?xml version="1.0" encoding="utf-8"?>`, no indentation, empty namespaces suppressed, and **a UTF-8 BOM `EF BB BF` before the declaration (inferred, .NET default `Encoding.UTF8` preamble)**. wism sends no BOM and works, so the gateway tolerates both.
- Inbound dispatch uses the **header type**, not the XML root (`XmlDocumentTypeParser.parseDocumentType`, `ResponseHandler.cs:62`).
- Outbound writes are queued (`ConcurrentQueue`) and written one `BeginWrite` at a time. A log warning fires when the queue holds more than 2 (`GatewayContext.cs:405-467`).

### Message types (`EnXmlInterfaceType`, `C#:…/GatewayInterface/EnXmlInterfaceType.cs`)

| # | Name | Direction (direct/LAN mode) | Used by Smartset PC? |
|---|---|---|---|
| 0 | PortalLogonRequest `<portal-logon-request rnd=…>` | GW → portal | no (cloud) |
| 1 | PortalLogonResponse | portal → GW | no |
| 2 | SystemconfigRequest `<read-systemconfig-request>` | client → GW | **yes** |
| 3 | SystemconfigResponse `<read-systemconfig-response>` | GW → client | **yes** |
| 4 | TgrBundleRequest `<tbreq>` | client → GW | **yes** |
| 5 | TgrBundleResponse `<tbres>` | GW → client | **yes** |
| 6 | ISMConfigRequest `<ism-config-request>` | client → GW | only on user action "read gateway config" |
| 7 | ISMConfigResponse `<ism-config-response>` | GW → client | idem |
| 8 | DirectLogonRequest `<direct-logon-request>` | client → GW | **yes** |
| 9 | DirectLogonResponse `<direct-logon-response>` | GW → client | **yes** |
| 10–13 | ISMProtocolConfig/Value Request/Response | – | no |
| 14 | BinaryData | – | no |
| 15 | **KeepAlive** — payload is 2 bytes, int16 BE counter | both | **yes** |
| 16 | PortalLogonRequestEncrypted | GW → portal | no |
| 17 | StartSequence `"<startSession/>"` | portal → GW | no (cloud only; `WriteStartSession` is never called in PC mode) |
| 18 | Unknown | – | – |

wism's `Ism7MessageType` (`wism:model/Ism7MessageType.java:6-25`) has the same ordinals.

---

## 3. Session messages (exact structures)

### 3.1 Logon
Request (`DirectLogonRequest.cs`), type 8:
```xml
<?xml version="1.0" encoding="utf-8"?><direct-logon-request><password>SECRET</password></direct-logon-request>
```
Response (`DirectLogonResponse.cs`), type 9. Attributes `state`, `sid`; elements (all optional for the deserializer):
```xml
<direct-logon-response state="ok|busy|error|invalidCredentials|pending" sid="…">
  <errormsg>…</errormsg>
  <installationname>…</installationname>
  <serialnumber>…</serialnumber>
  <date-time>…</date-time>
  <ism-softwareversion>…</ism-softwareversion>
  <ism-hardwareversion>…</ism-hardwareversion>
  <wlan-connected>true|false</wlan-connected>
  <type>…</type>
</direct-logon-response>
```
Handling (`NetworkConnector.cs:97-146`):
- If the type is not 9 → exception → `tcpClient.Close()`.
- `invalidCredentials` → error "Das Passwort ist ungültig" ("the password is invalid").
- `pending` → error "components are being detected (bus scan), try again in a few minutes".
- Anything else that is not `ok` (`busy`, `error`) → "Gateway refused connection: {errormsg}".

Observed on the reference installation (WOLF Link, fw 4.50; **no `sid` attribute and no `<errormsg>`**; values anonymised):
```xml
<direct-logon-response state="ok">
  <installationname>Wolf Link</installationname>
  <serialnumber>…</serialnumber>
  <date-time>2026-12-03T16:15:26</date-time>
  <ism-softwareversion>4.50</ism-softwareversion>
  <ism-hardwareversion>linkr-0</ism-hardwareversion>
  <wlan-connected>false</wlan-connected>
  <type>Link</type>
</direct-logon-response>
```
The gateway clock was about 3 min 40 s behind the host (`date-time` vs. log timestamp, UTC+1).

In every failure case the socket is closed (`NetworkConnector.cs:84-94`) and **no retry happens**. The `busy` state suggests the ISM7 limits concurrent sessions **(inferred)**.

The response `sid` is **ignored**. From here on the client uses its own local DB gateway id as `sid`/`gw` (the first gateway is typically `1` — **(inferred)**), and the gateway echoes it. Mismatches on responses are fatal (`ResponseHandler.cs:76-79,86-89,152-166`).

### 3.2 System config (sent immediately after logon `ok`)
```xml
<read-systemconfig-request sid="1"/>
```
(`SystemconfigRequest.cs`. **No `seq` attribute**; wism adds `seq="…"`.)

The Link 4.50 response (reference log) also carries elements that the C# model does not map (XmlSerializer ignores them):
```xml
<read-systemconfig-response sid="1">
  <gateway type="Link" softwareNumber="0" softwareVersion="450" wlan="true" g3="false"/>
  <errormsg></errormsg>
  <busconfig type="ebus"><busDevices>
    <busDevice ba="0x8" sv="0x70" sr="0x1" cfg="0x405A" did="0x21"/> …
  </busDevices></busconfig>
  <modbusconfig><busDevices/></modbusconfig>
</read-systemconfig-response>
```
Hex values come without zero padding (`0x8`, not `0x08`), and the same applies to `irs dl/dh`.
Response:
```xml
<read-systemconfig-response sid="1">
  <busconfig type="…">
    <busDevices>
      <busDevice ba="0x08" sv="0x.." sr="0x.." cfg="…" did="0x.."/> …
    </busDevices>
  </busconfig>
  <modbusconfig><busDevices><modBusDevice ba=".." sv=".." ty=".."/>…</busDevices></modbusconfig>
</read-systemconfig-response>
```
(`SystemconfigResponse.cs`. The `modbusconfig` item element name follows XmlSerializer defaults — **(inferred)**.)

If a later `read-systemconfig-response` arrives while the gateway is online and differs from the initial one, the client closes the connection (`SystemconfigChanged`; `ResponseHandler.cs:90-99,127-130`).

### 3.3 ISM config (on demand only)
```xml
<ism-config-request sid="1"/>     <!-- seq/installationname/dest-server/... optional, used for SET -->
```
The response `<ism-config-response sid seq>` contains `installationname, dest-server, dest-port, connect-portal, dhcp-active, ip-address, subnetmask, default-gateway, dns-nameserver, wlan-active, wlan-signal-strength-mW, ism-serialnumber, ism-softwareversion, ism-hardwareversion, date-time, mac-address-lan, mac-address-wlan` (`ISMConfigRequest.cs`, `ISMConfigResponse.cs`). It goes through the bundle queue with the 4-minute timeout (`BundleQueueWorker.cs:905-919`).

### 3.4 Keep-alive
- Frame: `00 00 00 02 | 00 0F | CC CC`, where CC is an int16 BE counter, pre-incremented and wrapping as a signed short (`GatewayContext.cs:368-381`, `DataExchange.cs:27-39`).
- The gateway sends KeepAlive frames too. The client reads the 2-byte counter and **does not validate it** (`ResponseHandler.cs:65-72`). Whether the GW echoes the counter is **(inferred)**.
- **Liveness tracking:** `LastMessageFromGatewayUTC` is updated whenever a frame header arrives (`GatewayContext.cs:258-268`).
- **Scheduler** (`ConnectionKeepAliveWorker.cs:64-72,163-224`, settings `Startup.cs:249-258`): `GatewayConnectionObserver` runs every **30 s** (first run 25 s after start), for online contexts only:
  - no frame from the GW for **≥ 30 s** → send keep-alive;
  - no frame for **≥ 240 s** → `TriggerCloseContextOnKeepAliveFailed(KeepAliveTimeout)` → `HandleMissingResponse` → `CloseStream()`.
- **Startup watchdogs:**
  - logon not finished within 60 s → close (checked every 30 s from t+15 s);
  - not online (busconfig finished) within 240 s → close (`BusconfigTimeout`);
  - in addition, the UI's `ConnectGatewayAsync` gives up after 60 × 2 s polls (`StandaloneServiceCommonImpl.cs:184-226`).

---

## 4. Telegram bundles (`tbreq` / `tbres`)

### 4.1 Request (`TelegrBundleRequest.cs`, root `tbreq`, type 4)
Attributes: `bn` (bundle/chunk id), `gw` (gateway id string), `ae` (abort-on-error bool, **always serialised**), `ty` ∈ `pull|push|write|remove|clear`.

Child elements in serialisation order:
- `ird` (InfonumberRead): attributes `se`, `ba`, `in` (int list, space-separated), `is` (sampling sec, emitted only if set — the PC app sets 60), `snr` (only if not empty).
- `mrd` / `mwr` (Modbus).
- `iwr` (InfonumberWrite): attributes `se`, `ba`, `in`, `dl`, `dh`, `snr`.
- `iwrx` (five-infonumber write): attributes `se`, `ba`, `in` (list), `db` (hex string).
- `erd` (error-state read): attributes `se`, `li` (comma-separated visible error-state bus addresses).
- `s03f1rd` and `s03f3wr` (time programs).

Base-class attribute order (`se`, `ba` first) is **(inferred)** from XmlSerializer behaviour.

Examples:
```xml
<tbreq bn="1000" gw="1" ae="true" ty="push">
  <ird se="A;17" ba="0x08" in="3101" is="60"/>
  <ird se="B;18;19" ba="0x35" in="4001" is="60"/>
</tbreq>
<tbreq bn="100" gw="1" ae="true" ty="write">
  <iwr se="A;42" ba="0x0C" in="10101" dl="0x2C" dh="0x01"/>
</tbreq>
<tbreq bn="1000" gw="1" ae="false" ty="remove"/>
```

- `se` grammar: `<marker>;<mapping-index>[;…]`. Markers: `A` one-to-one, `B` one-to-many, `C` many-to-one, `D` time-program 03F1, `E` five-infonumber service, `F` modbus block (`EntrySequenceType.cs`). The gateway echoes `se` in the response entries; the client uses it to map values back.
- `dl` and `dh` are `"0x%02X"` strings (`SpecialTelegramDataByteConverter.cs`).

**Bundle ids used by the official app:**

| bn | Purpose |
|---|---|
| 1 | Busconfig pull |
| 3 | Error-state push (`erd`) — sent directly, outside the queue, never removed |
| 10 | Preload pull |
| 100 | Write |
| 200 | Read-all pull |
| 300 | Datalog push |
| 600 | Modbus block push |
| 700 | Maintenance push |
| 1000 | Preload push |
| 5000 | Recurring pull |
| GUI ids | GUI subscriptions |

Chunks of one bundle get consecutive ids (`bn`, `bn+1`, …). Refs: `BundleQueueWorker.cs:47-49,380-431`, `BusconfigWriter.cs:101,130,208-223,380-405`.

**Chunking:** at most **20 entries per `tbreq`** (`MaxBundleSize=20`; an `iwrx`/E-entry counts as 5) and at most **7 for `s03f1rd`**. The `is` (sampling rate) value is 60. Ref: `Startup.cs:143-150`, `TelegrBundleRequestFactory.cs:300-308,471,677,727,764`.

### 4.2 Response (`TelegrBundleResponse.cs`, root `tbres`, type 5)
Attributes: `ts`, `gw`, `bn`, `st` (`OK|TO|BU|ER`), `emsg`.

Children:
- `irs`: attributes `se`, `ba`, `st`, `in`, `dl="0xLL"`, `dh="0xHH"`, `snr`. The value is `dh<<8 | dl`.
- `iac` (write acknowledge): same attributes as `irs`.
- `mrs`, `mac`, `sac` (attributes `snr`, `db`), `ers` (attributes `se`, `ba`, `index`, `code`, `start`, `stop`, `active`), `s03f2rs`, `s03f3ac`.

Response `bn == 3` goes to the fault-message handler. Any other `bn` goes to the queue.

### 4.3 Errors & write acknowledgement
- Per-entry `st`: `OK` → value valid, `TO` → timeout (bus device didn't answer), `ER`/`BU` → error/busy, mapped to `ParameterState.Error` (`ParameterState.MapParameterState`, `ParameterStore.cs:420-436`). For joined multi-telegram values, the first non-OK state wins (`TelegrBundleResponseEnumerator.cs:136-160`).
- **Bundle-level `st`/`emsg` are never evaluated** by the vendor client (only printed in `ToString`).
- **Write ack:** each written parameter is acknowledged by an `iac` whose `se` maps to the mapping index. Every `iac` entry that parses becomes `WriteAcknowledge`, **regardless of its `st`**. A written parameter with no `iac` → `Error`. There is no retry. Ref: `ParameterStore.cs:356-417`.
- Missing `tbres` for an outstanding chunk within **4 min** (`ResponseTimeout`) → `CloseStreamAndNotifyManager(MissingResponse)`: the **whole connection is dropped** (`BundleQueueWorker.cs:921-932`, `GatewayContext.cs:232-235`, `Startup.cs:138-141`).

### 4.4 Serialisation / pipelining (official)
- `SendBundleAsync` posts chunk 1 into a **bounded channel of capacity 1** (`Channel.CreateBounded(1)`). The next chunk is written only when a `tbres` with the **same `bn` as the current chunk** arrives (`CommitChunkSendNext`). Ref: `BundleQueueWorker.cs:120-216,327-364,371-378`.
- All bundle tasks (pull, write, subscribe, remove, ism-config) run behind a `SemaphoreSlim(1,1)` with a 10 min acquire timeout (`EnqueueTaskAsync`, `BundleQueueWorker.cs:763-828`). **So exactly one request is outstanding** (exceptions: keep-alives, and the one-off `bn=3` error-state push written directly).
- **Push bundles are removed around every pull:** `PullBundleAsync` = `UnsubscribePushBundlesAsync()` (one `ty="remove"` per subscribed bundle, each awaited) → pull → `SubscribePushBundlesAsync()` (`BundleQueueWorker.cs:448-453,489-540,752-761`). Non-awaited writes also remove and re-subscribe pushes (`WriteBundleAsync` with `removePushBundles = !ShouldAwait`, `:830-860`, `WriteParameterValuesConsumer.cs:68`).
- `remove` is sent only for bundles that actually have chunks. Removing a bundle id is one `tbreq` without children, which the GW answers with a `tbres` (the client waits for it).

---

## 5. Sequence diagrams

### 5.1 Connect / login / initial subscribe (official)
```
Client                                         ISM7 (:9092)
  | TCP SYN ----------------------------------->|   timeout 15s
  | TLS1.2 ClientHello (SNI ism7.server) ------>|   timeout 15s
  |<----------- ServerHello, Cert, CertRequest  |
  | Cert(pcapp-client-2017), KeyExch, Finished->|
  |<------------------------------- Finished    |   check: encrypted, signed, mutual auth
  | [8] <direct-logon-request><password>…       |
  |<-- [9] <direct-logon-response state="ok"…>  |   blocking read, 60s; must be type 9
  | [2] <read-systemconfig-request sid="1"/> -->|   start async read loop
  |<-- [3] <read-systemconfig-response sid=1>…  |
  | [4] tbreq bn=1 ty=pull (busconfig, ≤20) --->|   one chunk at a time
  |<-- [5] tbres bn=1 …                         |   (… bn=2, 3 … until done)
  | [4] tbreq bn=10 ty=pull (preload) --------->|
  |<-- [5] tbres bn=10 …                        |
  | [4] tbreq bn=3 ty=push <erd li="…"/> ------>|   error-state push, not queued
  | [4] tbreq bn=1000 ty=push (preload) ------->|
  |<-- [5] tbres bn=1000 … (+ bn=3 pushes)      |
  | [4] tbreq bn=600/300/700 ty=push (opt.) --->|
  |   ... gateway online (IsOnline=true) ...    |   must happen within 240s
  |<-- [5] tbres bn=1000/3/… (push on change)   |
  | (no frame for ≥30s) [15] 00 0F CCCC ------->|   checked every 30s
  |<-- [15] KeepAlive                           |
```

### 5.2 Pull or write while push bundles exist (official)
```
  | tbreq bn=1000 ty=remove ------------------->|
  |<--------------------------- tbres bn=1000   |
  | tbreq bn=100 ty=write <iwr …/> ------------>|
  |<-------------- tbres bn=100 <iac st=OK …/>  |
  | tbreq bn=1000 ty=push (re-subscribe) ------>|
  |<--------------------------- tbres bn=1000   |
```

### 5.3 Disconnect / shutdown (official) — **what actually happens**
```
User clicks "Disconnect" / browser tab unload (JS -> POST TriggerTerminate)
  -> LocalConnectionController.Disconnect/TriggerTerminate
  -> StandaloneServiceCommonImpl.DisconnectByUser -> Disconnect()
  -> GatewayContext.CloseStream():
       _isOpen=false; _isOnline=false
       _stream.Close()            // SslStream.Dispose, leaveInnerStreamOpen=false
                                  // .NET 6 SslStream.Dispose does NOT send close_notify
                                  // (only ShutdownAsync() does) (inferred)
       Util.CloseTcpClient(): tcpClient.Close(); tcpClient.Client?.Close()
                                  // no Shutdown(), no Linger -> FIN, or RST if
                                  // unread rx data (inferred)
  NO logoff telegram, NO 'remove' of push bundles (bn 3/1000/300/600/700 stay
  "subscribed" from the client's view), NO delay, BundleQueueWorker.Cancel()
  is never called (RunLoop leaks).

Tray "Beenden" (Exit) -> Window.Close() -> process exits; no Disconnect() at all,
  sockets are torn down by the OS.  (MainWindow.xaml.cs:27-30, App.cs, no
  shutdown hooks found)

Error paths (all = CloseStream(), no message):
  EOF from peer, read exception, frame >10240, logon failure, keep-alive 240s,
  chunk response timeout 4 min, systemconfig changed, busconfig 240s.
```
Refs: `LocalConnectionController.cs:45-49,62-67`; `StandaloneServiceCommonImpl.cs:79-94,230-239,283-286`; `GatewayContext.cs:252-256,343-356`; `Util.cs:16-24`; JS `wwwroot/js/app-all-20230405.min.js` (window event → `TriggerTerminate {SessionId}`).

### 5.4 Reconnect (official)
- **None automatic.** `gc_CloseHandler` marks the gateway offline in the DB and drops the context (`StandaloneServiceCommonImpl.cs:230-239`). The user has to press Connect again.
- On a manual (re)connect, the **new** connection is opened and logged in **before** the old context is closed, so there is briefly a 2nd session (`StandaloneServiceCommonImpl.cs:169-178`). The gateway therefore tolerates two sessions at least briefly **(inferred)**.
- The app holds exactly one `GatewayContext` (single-instance mutex on the app, `App.cs:43-67`).

---

## 6. Constants cheat-sheet

| Constant | Value | Ref |
|---|---|---|
| Ports | 9092 (TLS1.2, mTLS), 9091 (SSL3, legacy V1), UDP 30303 discovery | §1 |
| TCP connect / TLS handshake timeout | 15 s / 15 s | `Startup.cs:126`, `StandaloneServiceCommonImpl.cs:172` |
| Stream read/write timeout (sync) | 60 s | `GatewayContext.cs:175-176` |
| Max inbound frame payload | 10240 (practically 10234) | `GatewayContext.cs:81,298` |
| Max entries per `tbreq` | 20 (03F1 reads: 7) | `Startup.cs:148-149` |
| Chunk response timeout | 4 min → drop connection | `Startup.cs:140` |
| Keep-alive check period / send-after-idle / dead-after | 30 s / 30 s / 240 s | `Startup.cs:249-258` |
| Logon-phase / busconfig-phase watchdog | 60 s / 240 s | idem |
| `is` (bus sampling rate) | 60 s | `ParameterServiceSettings`, `InfonumberRead.cs:224-239` |
| Reconnect | none (manual) | §5.4 |

---

## 7. wism (`3bc9938`) — how it does the same things (short)

- **Connect:** Vert.x `NetClient`. On TLS connect it immediately sends logon. When **any** logon response arrives it sends `ism-config-request` **and** `read-systemconfig-request` back-to-back. Then it sends one PULL `tbreq` with all preflight telegrams (14 `ird` on the reference installation), then one PUSH `tbreq` with all `WISM_SUB_PARAMETERS` (93 `ird` on the reference installation). Refs: `PreparationController.java:137-153,158-234`, `PushController.java:72-100`.
- **Ids:** `gw=1`, `sid="1"`; `bn` is random in 0..32767 (`Ism7ClientImpl.java:51,119-138`). Every `tbreq` carries `ae="true"`, including `remove` (`TelegramService.java:92-103`). `se` is `"<A..N>;<ctId>"` (`TelegramService.java:121,218`). Written `dl`/`dh` values are lowercase hex (`0x1e`); the gateway answers in uppercase and accepts lowercase (reference log).
- **Keep-alive:** periodic every `keepAliveInterval` (deployed: 60 s), regardless of traffic (`Ism7Connection.java:170-174`). Dead-detection uses Vert.x `readIdleTimeout = 2.5 × 60 = 150 s` (`Ism7Connection.java:131`).
- **Reconnect (new):**
  - A `reconnectScheduled` guard stops double scheduling (`:51-52,187-192`).
  - Backoff is 30 s × 2^n, capped at 10 min (`:61-62,194-197`).
  - A "may be stuck, power-cycle" error is logged at attempt 3 (`:199-203`).
  - `reconnectAttempts` resets to 0 in `onConnected`, i.e. after TCP+TLS succeed, **not after logon** (`:145-151`).
  - `closedByRemote` skips `socket.close()` once the peer has closed (`:155-161,225-238`).
- **Health (new):** UP if a socket exists, or if reconnecting with attempts < 3; otherwise DOWN (`Ism7HealthCheck.java:33-54`).
- **Shutdown:** `@PreDestroy` → cancel timer → `socket.close()` (Netty SslHandler sends close_notify **(inferred)**, future **not awaited**) → `netClient.close()` (`Ism7Connection.java:91-99,225-248`). No `remove` of the push bundle.
- **Framing (new):** `RecordParser` fixed(4) → fixed(2+len). Length ≤0 or >512 KiB → log, then **reset to length mode and keep reading** (`Ism7ProtocolHandler.java:108,117-134`). A short body is discarded the same way (`:136-158`).

---

## 8. wism (`3bc9938`) divergences & bugs (ranked by likely impact on the "ISM7 locks up until power-cycle" symptom)

**Fixed since `964a3c2` (dropped from the list):**
- The double `scheduleReconnect()` from close and exception handlers is now guarded (`Ism7Connection.java:187-192`).
- The fixed 10 s reconnect is replaced by 30 s → 10 min exponential backoff (`:194-197`).
- The health check no longer reports DOWN during the first backoff cycles (`Ism7HealthCheck.java:45`).
- A negative or huge frame length no longer throws (but see #6).

### #1 Autoheal restarts defeat the backoff → immediate reconnects every few minutes against a stuck gateway — **HIGH**
- **wism:** `Ism7HealthCheck.java:45-50` reports DOWN once `reconnectAttempts >= 3`. Attempts 1–3 are scheduled at 30 s, 60 s and 120 s, so DOWN arrives about 90 s after the first failure.
- The image `HEALTHCHECK` (`Dockerfile:12`: 30 s interval, 3 retries) plus `willfarrell/autoheal` with `AUTOHEAL_CONTAINER_LABEL=all` and interval 60 s (as configured in the reference deployment) give a container restart roughly 2–3.5 min later.
- The new process connects **immediately at startup** (`PreparationController.onStart` → `doConnect(false)`, no initial delay), with `reconnectAttempts=0`.
- Net effect: against a gateway that refuses or drops sessions, wism makes about 4 connection attempts per ~4–6 min forever, and one of them is always a zero-delay connect right after a process restart (SIGTERM → `@PreDestroy` → unawaited `socket.close()`). The 10 min cap is never reached.
- **Official:** no automatic reconnect at all (§5.4).
- **Fix:** persist the backoff state (or the last-attempt time) across restarts. Never report DOWN merely because the gateway is unreachable; liveness should mean "process healthy". Otherwise exclude wism from autoheal.

### #2 Logon `state` ignored; backoff resets on TLS connect, not on logon — **HIGH**
- **wism:** `PreparationController.java:137-153`: the logon consumer runs on **any** `direct-logon-response` and never checks `state`. On `busy`/`pending`/`error`/`invalidCredentials` it still sends ism-config, systemconfig and tbreqs.
- `Ism7Connection.java:150` sets `reconnectAttempts = 0` in `onConnected`. If the gateway completes TLS and then rejects or drops the session (e.g. `busy` because the portal or another client holds it, or `pending` during a bus scan), every cycle restarts at the 30 s minimum.
- **Official:** `NetworkConnector.cs:126-137` treats every non-`ok` state as fatal, closes the socket, and does not retry. `pending` means "bus scan, retry in a few minutes".
- **Fix:** reset the backoff only after logon `ok` plus a successful systemconfig. On `pending`/`busy`, wait ≥5 min. On `invalidCredentials`, stop.

### #3 Oversized bundles (no chunking) — **MEDIUM** (downgraded: the reference log shows the Link 4.50 handles it)
- **wism:** `TelegramService.java:92-103,207-232` puts all parameters into one `tbreq`. On the reference installation the PUSH has **93 `ird`** (4300-byte request). The response took **15.2 s** and was **6338 bytes** (`st="OK"`, all entries OK). The vendor client would reject anything over 10240 bytes.
- **Official:** at most 20 entries per `tbreq` (`Startup.cs:143-150`).
- The capture shows no failure, but the vendor never sends bundles this large, and the response size is already about 62 % of the vendor client's frame limit. Any additional sub-parameters push it toward that limit **(inferred risk)**.

### #4 Pipelined requests, no single-outstanding discipline — **MEDIUM**
- **wism:**
  - `PreparationController.java:138-152`: ism-config and systemconfig go out in the same millisecond (reference log 15:19:05.559 for both).
  - `PushController.java:74-77,96-100`: `remove` and then `push` are sent without waiting.
  - `WriteController.java:119-126`: writes go out immediately from another event-loop thread, independent of outstanding requests and without remove/re-subscribe around them.
- **Official:** a semaphore plus a capacity-1 channel plus waiting for `tbres(bn)` (`BundleQueueWorker.cs:120-216,355-358,763-828`).
- In the reference log both writes were acknowledged in about 0.4 s with `iac st="OK"`, so there is no observed harm.

### #5 No response timeout; dead requests never detected — **MEDIUM**
- **wism:** `RequestResponse` has no timeout; the write consumer only logs "response received" (`WriteController.java:120-124`).
- Keep-alive echoes, answered by the gateway in about 20 ms on the reference installation, keep `readIdleTimeout` from ever firing. A session that is logically dead but still alive at TCP level (keep-alives answered, bundles not) would persist indefinitely.
- **Official:** a 4 min response timeout per chunk, after which the connection is closed (`BundleQueueWorker.cs:921-932`).

### #6 Invalid frame length → "skip and continue" desynchronises the stream — **MEDIUM (new)**
- **wism:** `Ism7ProtocolHandler.java:117-134,136-158`. On `len<=0`, `len>512 KiB`, or a short body, it resets to 4-byte length mode **on the same stream**. A real framing error means the byte stream is out of sync: the next 4 bytes of XML get parsed as a length, which yields more garbage frames or a stall, while the connection stays open and keep-alives keep it "alive".
- The class comment says a garbled header "can destabilise the ISM7 gateway". The data was coming *from* the gateway, so a client-side exception cannot by itself destabilise it.
- The 512 KiB limit is 50× the vendor's 10240.
- **Official:** if `len > 10240` it closes the connection (`GatewayContext.cs:298-301`).
- **Fix:** on any framing error, close the connection with backoff.

### #7 Shutdown is fire-and-forget; push bundle not removed — **LOW-MEDIUM** (low as a lockup cause, see TL;DR 1)
- **wism:** `Ism7Connection.java:91-99,225-248`. `socket.close()` is not awaited, and `netClient.close()` plus Vert.x teardown follow immediately. On Linux, closing a socket with **unread received data** (pushes arrive about every 60 s on the reference installation) sends **RST instead of FIN** **(inferred)**. There is no `ty="remove"`.
- `closedByRemote` (`:155-161,227-231`) is set from `closeHandler`, which also fires for local closes (read-idle timeout), so the name is misleading but harmless.
- **Official:** also no remove and an abrupt close (§5.3). The recommended Rust shutdown in §9 is cheap insurance.

### #8 Keep-alive semantics differ — **LOW**
- **wism:** sends unconditionally every 60 s and declares the connection dead after 150 s of read-idle. The counter wraps 32767 → 0 (`Ism7ClientImpl.java:155`).
- **Official:** sends only after ≥30 s of gateway silence and declares dead after 240 s.
- Reference installation: 243 keep-alives sent and 243 answered, each within about 20 ms.

### #9 Extra/unofficial requests at connect — **LOW**
- **wism:** sends `ism-config-request` on **every** connect and adds `seq` to `read-systemconfig-request` (`Ism7ClientImpl.java:144,147`). The official app does neither at connect.
- There is no `bn=3` error-state `erd` push (a functional gap only).

### #10 `bn` registry grows per connection; possible event-loop hang — **LOW**
- `Ism7ClientImpl.java:48,105,114,119-132`: every write adds a `tgrRequests` entry that is only cleared on reconnect. Once all 32768 ids are used, `generateId` spins forever on the event loop.
- `shutdownRequested` is non-volatile (`Ism7Connection.java:48`).

### #11 TLS parameters — **LOW (works today)**
- wism uses `trustAll` with no SNI; the official app sends SNI `ism7.server` and verifies against the LuCon root. The reference handshake took about 1.16 s (connect 15:19:04.325 → connected 15:19:05.483).

## 9. Recommendations for the Rust bridge (protocol side)

1. **Exactly one connection object, one task.** No parallel connects, and every close path is idempotent.
2. **Connect:** TCP (15 s) → TLS 1.2 with openssl, SNI `ism7.server`, client cert `pcapp-client-2017` (15 s) → logon → **check `state`**.
3. **Backoff:** the first retry after ≥30 s, then doubling to 10 min, with jitter. `pending`/`busy` → ≥5 min. `invalidCredentials` → stop and alert.
4. **Session startup:** `read-systemconfig-request sid=N` → wait for the response → chunked pulls → push subscriptions.
5. **Bundles:** ≤20 entries, strictly one in flight, 4 min timeout → reconnect with backoff. Remove pushes before pulls and writes, re-subscribe afterwards (matches the vendor app).
6. **Keep-alive:** after 30 s of GW silence, checked every ≤30 s; dead after 240 s of silence.
7. **Framing:** loop until the full 6-byte header plus `len` bytes are read; reject `len > 10234`.
8. **Graceful stop:** remove pushes (await) → close_notify → `SHUT_WR` → drain to EOF (≤2 s) → close. Persist "last disconnect time" so a restart waits at least 30 s.
9. **Health/liveness** must not trigger container restarts while backing off.

---

## 10. Evidence from the reference installation's logs (legacy wism `3bc9938`, 2026-12-03 15:19:04 → 19:22:32 UTC)

| Hypothesis | Log evidence | Verdict |
|---|---|---|
| Reconnect storms / duplicate sessions | Exactly **one** `Connecting` / `Connected` at container start (15:19:04 → 15:19:05.483). No reconnects, no socket errors, and only 1 WARN line in total (a Quarkus log-level notice). The log starts at the container start, so whatever preceded it (a lockup?) isn't captured. | **Not observable** in this window. Nothing refutes it, nothing confirms it. |
| Logon refused (`busy`/`pending`) | Logon answered in **75 ms** with `state="ok"` (no `sid`). | Not observed |
| Oversized bundle breaks the gateway | PULL 14 `ird` → `tbres` OK after **4.9 s**. PUSH **93 `ird`** (4300 B) → `tbres` OK after **15.2 s**, **6338 B** response. 1092 entry states seen, **all `OK`**. | Handled fine by the Link 4.50; downgraded to MEDIUM |
| Keep-alive mismatch | 243 sent / 243 answered, reply latency ≈20 ms, interval exactly 60 s | Fine |
| Push cadence | Push `tbres bn=9314` mostly every **54–67 s** (matches `is="60"`), 1–8 changed values each. One 116 s gap with no change. | Fine |
| Writes | 2 writes (`iwr`), acknowledged by `iac st="OK" snr="5023"` in **0.37 s / 0.45 s** | Fine |
| Gateway identity | `type=Link`, `ism-hardwareversion=linkr-0`, sw 4.50. ISM config shows `connect-portal=true` and `dest-server=www.wolf-smartset.de:56154`, i.e. **a cloud portal session runs in parallel** with the LAN session | New fact |
| Gateway clock | Logon `date-time` 16:15:26 vs. host 16:19:05 local, so about **−3 min 39 s**. `tbres ts` values show the same offset. | Cosmetic |

**What would confirm the lockup hypotheses:** logs spanning an actual lockup (they need to survive container restarts, e.g. via `docker logs --since` before autoheal recycles the container, or a file sink), plus autoheal's own log of restarts of `wism`. The key signals to look for:
- repeated `Scheduling ISM7 reconnect … (attempt N)` with N stuck at 1–3 across container restarts (#1/#2);
- logon responses with `state` ≠ `ok` (#2);
- `invalid payload length` / `partial frame` warnings (#6).

Also note that the parallel portal session means the gateway is **never** serving only wism. Whether a session limit counts the portal session can't be decided from this code **(inferred)**.
