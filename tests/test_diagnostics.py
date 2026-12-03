"""Diagnostics with private data redacted."""

from __future__ import annotations

import json

from homeassistant.core import HomeAssistant
import pytest
from pytest_homeassistant_custom_component.components.diagnostics import (
    get_diagnostics_for_config_entry,
)
from pytest_homeassistant_custom_component.typing import ClientSessionGenerator

from . import fake_wism
from .conftest import HOST, IDENTITY, PASSWORD, ConnectRecorder, SetupIntegration


async def test_diagnostics(
    hass: HomeAssistant,
    hass_client: ClientSessionGenerator,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
) -> None:
    entry = await setup_integration()
    gateway = wism_connect.gateway

    async def refuse(device: str, key: str, payload: str) -> None:
        raise fake_wism.CommandError("40 is above the maximum 30")

    gateway.write_handler = refuse
    with pytest.raises(Exception, match="maximum"):
        await entry.runtime_data.hub.async_write("bm_2_0", "5112", "40")

    diagnostics = await get_diagnostics_for_config_entry(hass, hass_client, entry)

    text = json.dumps(diagnostics)
    for secret in (HOST, PASSWORD, IDENTITY):
        assert secret not in text

    assert diagnostics["entry"]["data"]["host"] == "**REDACTED**"
    assert diagnostics["entry"]["data"]["password"] == "**REDACTED**"
    assert diagnostics["entry"]["data"]["port"] == 9092
    assert diagnostics["gateway"] == {
        "type": "ISM7",
        "firmware": "1.2.3",
        "identity": "**REDACTED**",
        "online": True,
    }
    assert diagnostics["catalog"] == {
        "source": "WOLF test catalog 1.0",
        "language": "en",
    }
    boiler = diagnostics["devices"][0]
    assert boiler["slug"] == "cgb_2_0"
    assert boiler["model"] == "CGB-2"
    assert boiler["platforms"] == {"binary_sensor": 1, "sensor": 3}
    assert boiler["states"]["3101"] == "45.3"
    assert diagnostics["refused_writes"] == [
        {
            "device": "bm_2_0",
            "key": "5112",
            "payload": "40",
            "error": "40 is above the maximum 30",
        }
    ]
