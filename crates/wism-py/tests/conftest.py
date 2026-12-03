"""Shared fixtures: a tiny hand-written catalog in the format `wism-datagen` produces.

The real catalog is generated from the official WOLF client and is not part of the
repository; these entries only mirror its shape.
"""

import json
from pathlib import Path

import pytest

CATALOG = {
    "format": 1,
    "source": "test",
    "devices": [],
    "views": [],
    "conditions": {},
    "parameters": [
        {
            "ptid": 1,
            "kind": "numeric",
            "name": "Kesseltemperatur",
            "service_code": "HG01",
            "unit": "°C",
            "control": "NumericInput",
            "remove_condition": "False",
            "read_only_condition": "True",
            "inactive_condition": "False",
            "decimals": 1,
        },
        {
            "ptid": 2,
            "kind": "numeric",
            "name": "Tagtemperatur",
            "unit": "°C",
            "control": "NumericInput",
            "remove_condition": "False",
            "read_only_condition": "False",
            "inactive_condition": "False",
            "min": "5",
            "max": "30",
            "step": "0.5",
            "decimals": 1,
        },
        {
            "ptid": 3,
            "kind": "list",
            "name": "Betriebsart",
            "control": "ComboBoxText",
            "remove_condition": "False",
            "read_only_condition": "False",
            "inactive_condition": "False",
            "options": [
                {"value": 0, "text": "Standby"},
                {"value": 2, "text": "Automatik"},
            ],
        },
        {
            "ptid": 4,
            "kind": "list",
            "name": "Brenner",
            "control": "ComboBoxText",
            "remove_condition": "False",
            "read_only_condition": "True",
            "inactive_condition": "False",
            "options": [{"value": 0, "text": "Aus"}, {"value": 1, "text": "Ein"}],
        },
        {
            "ptid": 5,
            "kind": "other",
            "name": "Intern",
            "control": "NO_DISPLAY",
            "remove_condition": "False",
            "read_only_condition": "True",
            "inactive_condition": "False",
        },
        {
            "ptid": 7,
            "kind": "numeric",
            "name": "Brennerstarts",
            "control": "NumericInput",
            "remove_condition": "False",
            "read_only_condition": "True",
            "inactive_condition": "False",
        },
        {
            "ptid": 12,
            "kind": "numeric",
            "name": "Warmwassersolltemperatur",
            "unit": "°C",
            "control": "NumericInput",
            "remove_condition": "False",
            "read_only_condition": "False",
            "inactive_condition": "False",
            "min": "20",
            "max": "65",
            "step": "1",
        },
        {
            "ptid": 13,
            "kind": "numeric",
            "name": "Datum",
            "control": "NumericInput",
            "remove_condition": "False",
            "read_only_condition": "True",
            "inactive_condition": "False",
        },
        {
            "ptid": 14,
            "kind": "list",
            "name": "Sommerbetrieb",
            "control": "ComboBoxText",
            "remove_condition": "False",
            "read_only_condition": "True",
            "inactive_condition": "False",
            "options": [{"value": 0, "text": "Nein"}, {"value": 1, "text": "Ja"}],
        },
        {
            "ptid": 11,
            "kind": "numeric",
            "name": "Pumpe",
            "control": "NumericInput",
            "remove_condition": "False",
            "read_only_condition": "True",
            "inactive_condition": "False",
        },
    ],
    "converters": [
        {"ctid": 1, "kind": "numeric16", "telegram": 5, "format": "SS10"},
        {"ctid": 2, "kind": "numeric16", "telegram": 8, "format": "SS10"},
        {"ctid": 3, "kind": "numeric16", "telegram": 9, "format": "US"},
        {"ctid": 4, "kind": "numeric16", "telegram": 10, "format": "US"},
        {"ctid": 5, "kind": "numeric16", "telegram": 11, "format": "US"},
        {"ctid": 7, "kind": "numeric32", "low": 552, "high": 553},
        {
            "ctid": 12,
            "kind": "numeric16",
            "telegram": 20,
            "format": "SS10",
            "service_read": 3,
            "service_write": 4,
        },
        {"ctid": 13, "kind": "date", "telegrams": [30, 31, 32]},
        {"ctid": 14, "kind": "numeric16", "telegram": 40, "format": "BOOL"},
        {
            "ctid": 11,
            "kind": "bit",
            "telegram": 370,
            "bit": 3,
            "on_value": 1,
            "format": "US",
        },
    ],
    "texts": {
        "Kesseltemperatur": {"en": "Boiler temperature"},
        "Betriebsart": {"en": "Operating mode"},
        "Automatik": {"en": "Automatic"},
        "Aus": {"en": "Off"},
        "Ein": {"en": "On"},
    },
}


@pytest.fixture
def catalog_json() -> str:
    return json.dumps(CATALOG)


@pytest.fixture
def catalog_file(tmp_path: Path, catalog_json: str) -> Path:
    path = tmp_path / "catalog.json"
    path.write_text(catalog_json, encoding="utf-8")
    return path


FIXTURES = Path(__file__).resolve().parents[2] / "wism-gateway" / "tests" / "fixtures"


@pytest.fixture
def legacy_pkcs12() -> bytes:
    """Client certificate encrypted with RC2-40, like the one of the official client."""
    return (FIXTURES / "legacy-rc2-client.p12").read_bytes()
