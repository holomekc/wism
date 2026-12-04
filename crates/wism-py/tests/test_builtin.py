"""The data built into the extension: the WOLF catalog and the official client certificate,
so the integration needs no files from the user."""

import wism


def test_has_the_wolf_catalog_built_in() -> None:
    catalog = wism.Catalog.default()
    assert catalog.source == "WOLF Smartset 4.0.7"
    assert {"de", "en"} <= set(catalog.languages)


def test_loads_the_built_in_catalog_with_one_language() -> None:
    catalog = wism.Catalog.default(languages=["fr"])
    assert catalog.language == "fr"
    assert catalog.languages == wism.Catalog.default().languages


def test_the_built_in_catalog_describes_wolf_parameters() -> None:
    entity = wism.Catalog.default().describe(90001, language="en")
    assert entity is not None
    assert entity is not None
    assert entity.platform == "sensor"
    assert entity.unit == "°C"


def test_has_the_official_client_certificate_built_in() -> None:
    pkcs12, password = wism.default_client_cert()
    assert isinstance(pkcs12, bytes)
    assert wism.load_identity(pkcs12, password) == "pcapp-client-2017"
