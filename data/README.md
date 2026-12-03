# data

The `wism-data` crate: builds the WOLF data into wism, so no files are needed at runtime.

| File | |
|---|---|
| `catalog.json` | devices, parameters, conversion, translations; generated with `tools/wism-datagen` (see [docs/data.md](../docs/data.md)) |
| `client.pfx` | the client certificate the gateways require (no password) |

Both belong to WOLF GmbH. The certificate is the one published in
[zivillian/ism7mqtt](https://github.com/zivillian/ism7mqtt).

Both can be replaced at runtime: `WISM_CATALOG`, `WISM_CLIENT_CERT` (+ `_PASSWORD`), see
[docs/running.md](../docs/running.md).
