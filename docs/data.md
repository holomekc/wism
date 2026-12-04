# WOLF data

wism knows devices, parameters, value conversion, visibility rules and translations from a
**catalog** generated from the data files of the WOLF Smartset PC software. The catalog and the
client certificate are built in, as is the root CA of the gateway certificates (see
[data/README.md](../data/README.md)).

`--catalog` / `WISM_CATALOG` replaces the built-in catalog, for example with one generated from
a newer WOLF release.

## Generating the catalog

To regenerate `data/catalog.json` (or a catalog for another WOLF release):

1. Get the official installer (WOLF Smartset PC 4.0.7) and extract it.
2. Decrypt the `system-config/*.dat` files (AES-256-CBC, key derived with PBKDF2-SHA1 from a
   passphrase in the client) into XML: `device.xml`, `parameter.xml`, `parameter_order.xml`,
   `converter.xml`, `gui.xml`, `schema_view.xml`, `fault_messages.xml`, `dictionary.xml`.
3. Decompile `LuCon.Common.ConditionService.dll` (for example with ILSpy) to get the
   `C_*.cs` condition classes.
4. Run

   ```sh
   cargo run -p wism-datagen --release -- \
     --xml <xml dir> --conditions <C_*.cs dir> \
     --source "WOLF Smartset 4.0.7" --out data/catalog.json
   ```

The generator refuses to write a catalog that wism cannot load (unknown condition methods,
dangling condition references, malformed option lists).

## Contents

| Part | Source | Count (4.0.7) |
|---|---|---|
| Device templates with parameter references | `device.xml` | 48 |
| Parameter descriptors (name, unit, range, options, conditions) | `parameter.xml`, `parameter_order.xml` | 5516 |
| Converter layouts (telegrams, format, service numbers) | `converter.xml` | 5436 (2680 Modbus / 03F1 time programs not supported yet) |
| View templates (menu, tab, group, which parameters per device) | `gui.xml` | 220 |
| Plant schematics (parameters at the ports of a device, flag `schematic`) | `schema_view.xml` | 28 templates, 258 parameters |
| Visibility conditions | `C_*.cs` | 1058 |
| Fault messages | `fault_messages.xml` | 440 |
| Translations of the texts above | `dictionary.xml` | 3468 texts, 22 languages |

## Memory

wism loads only the configured language and parses the catalog while inflating it: about
7 MiB of heap instead of 17 MiB with all languages. To measure (heap per loading step,
detection and plan of the reference installation):

```sh
cargo run --release -p wism-bridge --features wism-gateway/vendored --example catalog_memory -- en
```
