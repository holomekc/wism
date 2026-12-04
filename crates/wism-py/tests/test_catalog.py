"""The catalog and entity description, as the Home Assistant integration will use them."""

from decimal import Decimal
from pathlib import Path
from typing import Any

import pytest
import wism


def describe(catalog: wism.Catalog, ptid: int, **options: Any) -> wism.Parameter:
    parameter = catalog.describe(ptid, **options)
    assert parameter is not None
    return parameter


def test_loads_a_catalog_from_json(catalog_json: str) -> None:
    catalog = wism.Catalog.from_json(catalog_json)
    assert catalog.source == "test"
    assert catalog.languages == ["de", "en"]


def test_loads_a_catalog_from_a_file(catalog_file: Path) -> None:
    assert wism.Catalog.load(str(catalog_file)).source == "test"


def test_rejects_an_invalid_catalog() -> None:
    with pytest.raises(wism.CatalogError, match="invalid catalog"):
        wism.Catalog.from_json("{}")


def test_rejects_a_missing_file(tmp_path: Path) -> None:
    with pytest.raises(OSError):
        wism.Catalog.load(str(tmp_path / "missing.json"))


def test_translates_texts(catalog_json: str) -> None:
    catalog = wism.Catalog.from_json(catalog_json)
    assert catalog.translate("Betriebsart", "en") == "Operating mode"
    assert catalog.translate("Betriebsart", "fr") == "Betriebsart"


def test_loads_every_language_by_default(catalog_json: str) -> None:
    assert wism.Catalog.from_json(catalog_json).language is None


def test_keeps_the_first_preferred_language_the_catalog_has(catalog_json: str) -> None:
    catalog = wism.Catalog.from_json(catalog_json, languages=["fr", "en"])
    assert catalog.language == "en"
    assert catalog.translate("Betriebsart", "en") == "Operating mode"
    # every language is still listed, for choosing one
    assert catalog.languages == ["de", "en"]
    assert wism.Catalog.from_json(catalog_json, languages=["ja"]).language == "de"


def test_names_in_a_language_that_is_not_loaded_stay_german(catalog_json: str) -> None:
    catalog = wism.Catalog.from_json(catalog_json, languages=["de"])
    assert catalog.translate("Betriebsart", "en") == "Betriebsart"


def test_loads_one_language_from_a_file(catalog_file: Path) -> None:
    assert wism.Catalog.load(catalog_file, languages=["en"]).language == "en"


def test_describes_a_read_only_temperature(catalog_json: str) -> None:
    entity = wism.Catalog.from_json(catalog_json).describe(1, language="en")
    assert entity is not None
    assert entity.platform == "sensor"
    assert entity.name == "Boiler temperature"
    assert entity.unit == "°C"
    assert entity.device_class == "temperature"
    assert entity.state_class == "measurement"
    assert entity.display_precision == 1
    assert entity.entity_category is None
    assert entity.enabled_by_default is True
    assert entity.writable is False
    assert entity.telegrams == [5]


def test_describes_a_writable_number_with_the_wolf_limits(catalog_json: str) -> None:
    entity = wism.Catalog.from_json(catalog_json).describe(2, writable=True)
    assert entity is not None
    assert entity.platform == "number"
    assert (entity.min, entity.max, entity.step) == (5.0, 30.0, 0.5)
    assert entity.unit == "°C"
    assert entity.device_class == "temperature"
    assert entity.display_precision == 1
    assert entity.writable is True


def test_describes_option_lists_as_select_or_enum_sensor(catalog_json: str) -> None:
    catalog = wism.Catalog.from_json(catalog_json)
    select = catalog.describe(3, writable=True, language="en")
    assert select is not None
    assert select.platform == "select"
    assert select.options == {0: "Standby", 2: "Automatic"}
    enum = catalog.describe(3, language="en")
    assert enum is not None
    assert enum.platform == "sensor"
    assert enum.device_class == "enum"
    assert enum.options == {0: "Standby", 2: "Automatic"}


def test_describes_off_on_lists_as_binary(catalog_json: str) -> None:
    catalog = wism.Catalog.from_json(catalog_json)
    assert describe(catalog, 4).platform == "binary_sensor"
    assert describe(catalog, 4, writable=True).platform == "switch"


def test_marks_installer_parameters(catalog_json: str) -> None:
    entity = wism.Catalog.from_json(catalog_json).describe(1, expert=True, language="en")
    assert entity is not None
    assert entity.name == "Boiler temperature (HG01)"
    assert entity.entity_category == "diagnostic"
    assert entity.enabled_by_default is False


def test_skips_parameters_the_official_client_hides(catalog_json: str) -> None:
    catalog = wism.Catalog.from_json(catalog_json)
    assert catalog.describe(5) is None
    assert catalog.describe(999) is None


def test_decodes_raw_values_into_home_assistant_states(catalog_json: str) -> None:
    catalog = wism.Catalog.from_json(catalog_json)
    temperature = describe(catalog, 1).decode(bytes([0x00, 0xD7]))
    assert (temperature, type(temperature)) == (Decimal("21.5"), Decimal)
    # 32-bit counter from [high][low]
    assert describe(catalog, 7).decode(bytes([0x00, 0x01, 0x00, 0x02])) == 65538
    # a bit of a status word, and an off/on list
    assert describe(catalog, 11).decode(bytes([0x00, 0x08])) is True
    assert describe(catalog, 11).decode(bytes([0x00, 0x00])) is False
    assert describe(catalog, 4, writable=True).decode(bytes([0x00, 0x01])) is True
    # option lists: the key, which `options` maps to the translated text
    mode = describe(catalog, 3, writable=True).decode(bytes([0x00, 0x02]))
    assert (mode, type(mode)) == (2, int)


def test_decodes_not_available_as_none(catalog_json: str) -> None:
    assert describe(wism.Catalog.from_json(catalog_json), 1).decode(b"\x80\x00") is None


def test_reports_undecodable_raw_data(catalog_json: str) -> None:
    with pytest.raises(wism.ConvertError):
        describe(wism.Catalog.from_json(catalog_json), 1).decode(b"\x00")


def test_encodes_valid_writes_into_telegram_words(catalog_json: str) -> None:
    entity = wism.Catalog.from_json(catalog_json).describe(2, writable=True)
    assert entity is not None
    assert entity.encode("21.5") == [(8, 215)]
    select = wism.Catalog.from_json(catalog_json).describe(3, writable=True, language="en")
    assert select is not None
    assert select.encode("Automatic") == [(9, 2)]
    switch = wism.Catalog.from_json(catalog_json).describe(4, writable=True)
    assert switch is not None
    assert switch.encode("on") == [(10, 1)]


@pytest.mark.parametrize("payload", ["31", "21.3", "warm"])
def test_refuses_writes_outside_the_wolf_data(catalog_json: str, payload: str) -> None:
    entity = wism.Catalog.from_json(catalog_json).describe(2, writable=True)
    assert entity is not None
    with pytest.raises(wism.CommandError):
        entity.encode(payload)


def test_refuses_writes_to_read_only_values(catalog_json: str) -> None:
    with pytest.raises(wism.CommandError, match="read-only"):
        describe(wism.Catalog.from_json(catalog_json), 1).encode("20")


def test_loads_a_catalog_from_a_path_object(catalog_file: Path) -> None:
    assert wism.Catalog.load(catalog_file).source == "test"


def test_decodes_read_only_option_lists_into_the_key(catalog_json: str) -> None:
    catalog = wism.Catalog.from_json(catalog_json)
    mode = describe(catalog, 3).decode(bytes([0x00, 0x02]))
    assert (mode, type(mode)) == (2, int)
    # a yes/no list stored as a boolean telegram is still an option list
    summer = describe(catalog, 14).decode(bytes([0x00, 0x01]))
    assert (summer, type(summer)) == (1, int)


def test_decodes_dates_as_text(catalog_json: str) -> None:
    date = describe(wism.Catalog.from_json(catalog_json), 13).decode(
        bytes([0x00, 0x03, 0x00, 0x0C, 0x00, 0x1A])
    )
    assert isinstance(date, str)
    assert "2026" in date


def test_exposes_the_service_numbers_of_reads_and_writes(catalog_json: str) -> None:
    catalog = wism.Catalog.from_json(catalog_json)
    hot_water = catalog.describe(12, writable=True)
    assert hot_water is not None
    assert (hot_water.read_service, hot_water.write_service) == (3, 4)
    assert hot_water.encode("50") == [(20, 500)]
    plain = catalog.describe(2, writable=True)
    assert plain is not None
    assert (plain.read_service, plain.write_service) == (None, None)
