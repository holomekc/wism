# Live test of the Rust bridge

> One reference installation (gas boiler, boiler module, mixer module, DHW system; gateway
> software 4.50), 2026-12-04, about 10 minutes at night. Notes for design decisions; no
> installation data.

## TLS
- The gateway presents a leaf certificate with `CN = ism7.server`, issued by
  `CN = LuCon Root CA (direct)`, valid 2015 to 2035.
- Verified with the shipped root and hostname `ism7.server`: OK. Default verification can use
  exactly these rules.

## Subscriptions
- 93 entries subscribed in chunks of 20, all with initial values.
- Pushes arrive only on change: in 120 s at night one push; in a 6-minute run boiler and flow
  temperatures changed 5–6 times (about once a minute at 60 s sampling).
- Polling 106 values every 120 s alongside 39 active subscriptions: no errors, no reconnects,
  pushes kept arriving. The official client never does this; the gateway tolerates it.

## Closing
- After our close the gateway closed its side 4.7 s later (`ClosedByClient`), close to the
  former 5 s `close_timeout`.
- The bridge's shutdown ended its session cleanly in 0.14 s.

## Resources (Raspberry Pi, aarch64)
- Bridge: 40 MB RSS (peak 41 MB), 0.09 s CPU in 312 s, 5 threads, 8.3 MB binary.
- Most of the memory is assumed to be the catalog (all devices, all languages).

## Findings
- First detection without an inventory was not counted for discovery cleanup ("refused other
  reads than before" with no previous detection).
- Error-history parameters of the boiler read `0x80008000` (`0x8000` per 16-bit word): a
  "no entry" marker, not a value.
