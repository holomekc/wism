"""Diagnostics with private data redacted."""

from __future__ import annotations

import json

from homeassistant.core import HomeAssistant
from homeassistant.exceptions import HomeAssistantError
import pytest
from pytest_homeassistant_custom_component.components.diagnostics import (
    get_diagnostics_for_config_entry,
)
from pytest_homeassistant_custom_component.typing import ClientSessionGenerator

from .conftest import HOST, IDENTITY, PASSWORD, SetupIntegration


async def test_diagnostics(
    hass: HomeAssistant,
    hass_client: ClientSessionGenerator,
    setup_integration: SetupIntegration,
) -> None:
    entry = await setup_integration()
    with pytest.raises(HomeAssistantError, match="out of range"):
        await entry.runtime_data.hub.async_write("wwsystem_bm_2_0", "350009", "70")

    diagnostics = await get_diagnostics_for_config_entry(hass, hass_client, entry)

    text = json.dumps(diagnostics)
    for secret in (HOST, PASSWORD, IDENTITY):
        assert secret not in text

    assert diagnostics["entry"]["data"]["host"] == "**REDACTED**"
    assert diagnostics["entry"]["data"]["password"] == "**REDACTED**"
    assert diagnostics["entry"]["data"]["port"] == 9092
    assert diagnostics["gateway"] == {
        "type": "ISM7",
        "firmware": "4.50",
        "identity": "**REDACTED**",
        "online": True,
        "connection": {"reason": None, "error": None, "next_attempt": None},
    }
    assert diagnostics["catalog"]["source"].startswith("WOLF")
    boiler = diagnostics["devices"][0]
    assert boiler["slug"] == "cgb_2_1"
    assert boiler["model"] == "CGB-2"
    assert boiler["via"] is None
    assert boiler["platforms"] == {"binary_sensor": 3, "sensor": 17}
    assert boiler["states"]["180005"] == "45.3"
    assert diagnostics["refused_writes"] == [
        {
            "device": "wwsystem_bm_2_0",
            "key": "350009",
            "payload": "70",
            "error": "70 is out of range",
        }
    ]
