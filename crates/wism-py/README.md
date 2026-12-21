<img src="https://raw.githubusercontent.com/holomekc/wism/main/custom_components/wism/brand/icon@2x.png" alt="wism" width="96" align="right">

# wism (Python)

The core of wism for the native Home Assistant integration: the WOLF ISM7 / WOLF Link gateway
protocol, device detection and value conversion, implemented in Rust.

```python
import wism

catalog = wism.Catalog.default(languages=["en"])  # only the texts of this language
gw = await wism.Gateway.connect(host, password)
installation = await gw.detect(catalog, language="en", expert=False)
await gw.start(installation)
async for changes in gw.changes():
    ...
await gw.close()
```

`wism.testing.FakeGateway` runs the same code against an in-memory gateway, for tests.
The API is described in
[docs/ha-integration.md](https://github.com/holomekc/wism/blob/main/docs/ha-integration.md).
