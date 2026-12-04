# data

The `wism-data` crate: builds the WOLF data into wism, so no files are needed at runtime.

| File | |
|---|---|
| `catalog.json` | devices, parameters, conversion, translations; generated with `tools/wism-datagen` (see [docs/data.md](../docs/data.md)) |
| `client.pfx` | the client certificate the gateways require (no password) |
| `gateway-root.pem` | the root CA the gateway certificates are verified against (`LuCon Root CA (direct)`, certificate only) |
| `translation-keys.json` | the keys of the Home Assistant integration's translation files; generated with `tools/wism-translations` (see [docs/ha-integration.md](../docs/ha-integration.md#translations)) |

The first three belong to WOLF GmbH. The client certificate is the one published in
[zivillian/ism7mqtt](https://github.com/zivillian/ism7mqtt); the root CA ships with WOLF
Smartset PC.

They can be replaced at runtime: `WISM_CATALOG`, `WISM_CLIENT_CERT` (+ `_PASSWORD`),
`WISM_GATEWAY_ROOT`, see [docs/running.md](../docs/running.md).
