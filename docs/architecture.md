# Architecture

wism connects a WOLF ISM7 gateway to MQTT (and Home Assistant). The code is a Cargo
workspace organised as ports and adapters: pure crates hold the domain knowledge and are
tested without network; thin adapter crates do I/O.

```
                 ┌──────────────┐
                 │     wism     │  binary: config, wiring, health, signals
                 └──────┬───────┘
        ┌───────────────┼────────────────┬──────────────────┐
        ▼               ▼                ▼                  ▼
 ┌─────────────┐ ┌─────────────┐ ┌───────────────┐ ┌───────────────┐
 │wism-gateway │ │  wism-mqtt  │ │ wism-analysis │ │  (later: HA   │
 │ ISM7 I/O,   │ │ topics, HA  │ │ heating check │ │  integration, │
 │ TLS, session│ │ discovery   │ │ (pure rules)  │ │  Python)      │
 └──────┬──────┘ └──────┬──────┘ └───────┬───────┘ └───────────────┘
        │               │                │
        ▼               ▼                ▼
 ┌─────────────┐ ┌──────────────────────────────┐
 │ wism-proto  │ │          wism-model           │
 │ frames, XML │ │ WOLF data, devices, params,   │
 │ messages    │ │ conversion, device detection  │
 └─────────────┘ └──────────────────────────────┘
```

## Crates

| Crate | Responsibility | I/O |
|---|---|---|
| `wism-proto` | frame codec, message types, request/response XML | none |
| `wism-model` | WOLF data set (generated from the official app), device templates, parameters, value conversion raw ↔ value, device detection, parameter availability | none |
| `wism-data` (in `data/`) | the WOLF catalog and the official client certificate, built in (see [data.md](data.md)) | none |
| `wism-gateway` | TLS connection, login, keep-alive, clean shutdown, request correlation, read scheduling (push + chunked poll) | network |
| `wism-analysis` | KPIs and heating-check rules over time series | none |
| `wism-mqtt` | topic schema, Home Assistant discovery, write commands | network |
| `wism-py` | Python bindings (PyO3) for the native Home Assistant integration, see [ha-integration.md](ha-integration.md) | via the crates it wraps |
| `wism` | configuration, wiring, health endpoint, graceful shutdown | process |

## Rules

- Dependencies point inwards: adapters depend on pure crates, never the other way.
- Boundaries are traits (`Gateway`, `Publisher`, `Clock`), so the application layer is tested
  with fakes.
- WOLF knowledge comes from data generated out of the official app, not from hand-written
  tables in code. The generator lives in `tools/`.
- TDD per feature: failing test → minimal implementation → refactor → review.
- No `unwrap` in non-test code; errors are typed (`thiserror`) in libraries.
