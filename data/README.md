# data — WOLF data built into wism

This directory is the `wism-data` crate. It builds the two files below into the `wism` binary
and the Python extension, so neither needs files from the user. Both come from the official
WOLF software and belong to WOLF GmbH. They are shipped here because both are already
public: other open-source WOLF projects on GitHub publish them (sources below).

| File | What it is |
|---|---|
| `catalog.json` | devices, parameters, value conversion, visibility rules, fault messages and translations, generated from the data files of the official WOLF Smartset PC software 4.0.7 |
| `client.pfx` | the PKCS#12 client certificate of the official WOLF client; the gateways only accept TLS clients that present it |

## catalog.json

Generated with `tools/wism-datagen` from WOLF Smartset PC 4.0.7 (`"source": "WOLF Smartset
4.0.7"` in the file). [docs/data.md](../docs/data.md) describes how to regenerate it from the
official installer and what it contains. The build compresses it (DEFLATE, about 0.9 MB in the
binary instead of 6 MB).

## client.pfx

The certificate of the official WOLF Smartset client:

| | |
|---|---|
| Subject | `CN=pcapp-client-2017` |
| Issuer | `CN=LuCon Root CA (direct)` |
| Valid | 2017-06-19 to 2037-06-19 |
| Certificate SHA-256 | `41:58:2E:02:E6:02:BD:AD:D2:66:C2:A5:26:9E:AA:77:E1:22:8D:68:CD:AD:B8:AC:BF:2B:6C:8A:AD:A6:41:6D` |
| File SHA-256 | `0d6b9efa3fa0a152e01f0f6a638b97823966a75b871bd51ab44ae751ab52b8a7` |
| Password | none (empty) |
| Encryption | RC2-40 (certificate), 3DES (key); needs OpenSSL's legacy provider, which wism vendors |

The file is a byte-identical copy of `src/ism7ssl/Resources/client.pfx` in
[zivillian/ism7mqtt](https://github.com/zivillian/ism7mqtt), added there in commit
`78d56ffc3c3b8f1a15c5f2c370cc91eb27e86c62` (2024-08-24):
<https://raw.githubusercontent.com/zivillian/ism7mqtt/79918120c53bd6d4e092af227263dbb3367d64d4/src/ism7ssl/Resources/client.pfx>.
The same file is in [andeedotnet/ism7mysql](https://github.com/andeedotnet/ism7mysql)
(`app/resources/ssl/client.pfx`). The same certificate is published as PEM in
[Tom74HH/wolflink-local](https://github.com/Tom74HH/wolflink-local)
(`custom_components/wolflink_local/local/client-cert.pem`) and
[achmed20/ism7hass](https://github.com/achmed20/ism7hass) (`internal/ism7/resources/client.pem`).
The copy inside the official installer has the same certificate and key, stored with a
password; the published copy has none.

To check it:

```sh
openssl pkcs12 -legacy -in data/client.pfx -passin pass: -nokeys | openssl x509 -noout -subject -fingerprint -sha256
```

## Overrides

Both can be replaced at runtime: `--catalog` / `WISM_CATALOG` and `--client-cert` /
`WISM_CLIENT_CERT` (+ `WISM_CLIENT_CERT_PASSWORD`), see [docs/running.md](../docs/running.md).
