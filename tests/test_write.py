"""Writes from number, select and switch entities."""

from __future__ import annotations

from decimal import Decimal

from homeassistant.components.number import ATTR_VALUE, SERVICE_SET_VALUE
from homeassistant.components.select import ATTR_OPTION, SERVICE_SELECT_OPTION
from homeassistant.const import ATTR_ENTITY_ID, SERVICE_TURN_OFF, SERVICE_TURN_ON
from homeassistant.core import HomeAssistant
from homeassistant.exceptions import HomeAssistantError
import pytest

from custom_components.wism.const import DOMAIN

from . import fake_wism
from .conftest import ConnectRecorder, SetupIntegration
from .test_entities import ECO, PROGRAM, SETPOINT


@pytest.mark.parametrize(
    ("value", "payload"), [(22.0, "22"), (22.5, "22.5"), (5.0, "5"), (29.5, "29.5")]
)
async def test_number_writes_and_shows_read_back(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
    value: float,
    payload: str,
) -> None:
    await setup_integration()
    gateway = wism_connect.gateway

    async def read_back(device: str, key: str, payload: str) -> Decimal:
        return Decimal(payload)

    gateway.write_handler = read_back

    await hass.services.async_call(
        "number",
        SERVICE_SET_VALUE,
        {ATTR_ENTITY_ID: SETPOINT, ATTR_VALUE: value},
        blocking=True,
    )

    assert gateway.writes == [{"device": "bm_2_0", "key": "5112", "payload": payload}]
    assert float(hass.states.get(SETPOINT).state) == value


async def test_select_writes_option_key(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
) -> None:
    await setup_integration()
    gateway = wism_connect.gateway

    async def read_back(device: str, key: str, payload: str) -> int:
        return int(payload)

    gateway.write_handler = read_back

    await hass.services.async_call(
        "select",
        SERVICE_SELECT_OPTION,
        {ATTR_ENTITY_ID: PROGRAM, ATTR_OPTION: "Heating"},
        blocking=True,
    )

    assert gateway.writes == [{"device": "bm_2_0", "key": "5113", "payload": "2"}]
    assert hass.states.get(PROGRAM).state == "Heating"


@pytest.mark.parametrize(
    ("service", "payload", "state"),
    [(SERVICE_TURN_ON, "1", "on"), (SERVICE_TURN_OFF, "0", "off")],
)
async def test_switch_writes(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
    service: str,
    payload: str,
    state: str,
) -> None:
    await setup_integration()
    gateway = wism_connect.gateway

    async def read_back(device: str, key: str, payload: str) -> bool:
        return payload == "1"

    gateway.write_handler = read_back
    if service == SERVICE_TURN_OFF:
        gateway.push(fake_wism.Change("bm_2_0", "5114", True))
        await hass.async_block_till_done()

    await hass.services.async_call(
        "switch", service, {ATTR_ENTITY_ID: ECO}, blocking=True
    )

    assert gateway.writes == [{"device": "bm_2_0", "key": "5114", "payload": payload}]
    assert hass.states.get(ECO).state == state


@pytest.mark.parametrize(
    ("error", "translation_key"),
    [
        (fake_wism.CommandError("22.3 is not a multiple of 0.5"), "command_rejected"),
        (fake_wism.GatewayError("gateway offline"), "write_failed"),
    ],
)
async def test_write_errors_are_translated(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
    error: fake_wism.WismError,
    translation_key: str,
) -> None:
    await setup_integration()
    gateway = wism_connect.gateway

    async def refuse(device: str, key: str, payload: str) -> Decimal:
        raise error

    gateway.write_handler = refuse

    with pytest.raises(HomeAssistantError) as raised:
        await hass.services.async_call(
            "number",
            SERVICE_SET_VALUE,
            {ATTR_ENTITY_ID: SETPOINT, ATTR_VALUE: 22.0},
            blocking=True,
        )

    assert raised.value.translation_domain == DOMAIN
    assert raised.value.translation_key == translation_key
    assert raised.value.translation_placeholders == {"error": str(error)}
    assert str(error) in str(raised.value)
    assert hass.states.get(SETPOINT).state == "21.5"
