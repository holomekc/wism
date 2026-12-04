"""Writes from number, select and switch entities, through the library to the fake."""

from __future__ import annotations

from homeassistant.components.number import ATTR_VALUE, SERVICE_SET_VALUE
from homeassistant.components.select import ATTR_OPTION, SERVICE_SELECT_OPTION
from homeassistant.const import ATTR_ENTITY_ID, SERVICE_TURN_OFF, SERVICE_TURN_ON
from homeassistant.core import HomeAssistant
from homeassistant.exceptions import HomeAssistantError
import pytest
from wism.testing import FakeGateway

from custom_components.wism.const import DOMAIN
from custom_components.wism.number import format_number

from .conftest import DHW_PROGRAM, DHW_SET_POINT, ONE_TIME_DHW, SetupIntegration
from .test_entities import ONE_TIME, PROGRAM, SETPOINT, state_of

CORRECTION = "number.circuit_with_mixer_1_set_value_correction"


def written(fake: FakeGateway) -> list[tuple[int, int, int | None]]:
    return [
        (write["bus_address"] or 0, write["infonumber"] or 0, write["value"])
        for write in fake.writes()
    ]


@pytest.mark.parametrize(("value", "raw"), [(55.0, 550), (25.0, 250), (65.0, 650)])
async def test_number_writes_and_shows_read_back(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
    value: float,
    raw: int,
) -> None:
    await setup_integration()

    await hass.services.async_call(
        "number",
        SERVICE_SET_VALUE,
        {ATTR_ENTITY_ID: SETPOINT, ATTR_VALUE: value},
        blocking=True,
    )

    # The hot water system is written at the control module's write address.
    assert [(i, v) for _, i, v in written(fake_gateway)] == [(DHW_SET_POINT[1], raw)]
    assert float(state_of(hass, SETPOINT)) == value


async def test_number_writes_negative_fractions(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    await setup_integration()

    await hass.services.async_call(
        "number",
        SERVICE_SET_VALUE,
        {ATTR_ENTITY_ID: CORRECTION, ATTR_VALUE: -1.5},
        blocking=True,
    )

    # -1.5 in tenths as a 16-bit word
    assert written(fake_gateway) == [(0x85, 10165, 0x10000 - 15)]
    assert state_of(hass, CORRECTION) == "-1.5"


async def test_select_writes_option_key(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    await setup_integration()

    await hass.services.async_call(
        "select",
        SERVICE_SELECT_OPTION,
        {ATTR_ENTITY_ID: PROGRAM, ATTR_OPTION: "Permanent"},
        blocking=True,
    )

    assert [(i, v) for _, i, v in written(fake_gateway)] == [(DHW_PROGRAM[1], 2)]
    assert state_of(hass, PROGRAM) == "Permanent"


@pytest.mark.parametrize(
    ("initial", "service", "raw", "state"),
    [(0, SERVICE_TURN_ON, 1, "on"), (1, SERVICE_TURN_OFF, 0, "off")],
)
async def test_switch_writes(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
    initial: int,
    service: str,
    raw: int,
    state: str,
) -> None:
    fake_gateway.set_value(*ONE_TIME_DHW, initial)
    await setup_integration()

    await hass.services.async_call(
        "switch", service, {ATTR_ENTITY_ID: ONE_TIME}, blocking=True
    )

    assert [(i, v) for _, i, v in written(fake_gateway)] == [(ONE_TIME_DHW[1], raw)]
    assert state_of(hass, ONE_TIME) == state


@pytest.mark.parametrize(
    ("value", "message"),
    [(55.5, "not a multiple of the step"), (70.0, "out of range")],
)
async def test_values_the_wolf_data_refuses_are_not_written(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
    value: float,
    message: str,
) -> None:
    """The library checks range and step; Home Assistant's own bounds are wider here."""
    entry = await setup_integration()
    # Bypass Home Assistant's range check to reach the library's.
    with pytest.raises(HomeAssistantError, match=message) as raised:
        await entry.runtime_data.hub.async_write(
            "wwsystem_bm_2_0", "350009", str(value)
        )

    assert raised.value.translation_domain == DOMAIN
    assert raised.value.translation_key == "command_rejected"
    assert fake_gateway.writes() == []
    assert state_of(hass, SETPOINT) == "50.0"
    assert entry.runtime_data.hub.refused_writes[-1]["payload"] == str(value)


async def test_step_violation_from_the_service_is_refused(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    """Rounding to the step's decimals removes float noise, not real step violations."""
    await setup_integration()

    with pytest.raises(HomeAssistantError) as raised:
        await hass.services.async_call(
            "number",
            SERVICE_SET_VALUE,
            {ATTR_ENTITY_ID: CORRECTION, ATTR_VALUE: 1.3},
            blocking=True,
        )

    assert raised.value.translation_key == "command_rejected"
    assert "1.3" in str(raised.value)
    assert fake_gateway.writes() == []


async def test_half_step_on_a_whole_number_is_refused_not_rounded(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    """55.5 on a step-1 set point is a real violation: never write 56 instead."""
    await setup_integration()

    with pytest.raises(HomeAssistantError) as raised:
        await hass.services.async_call(
            "number",
            SERVICE_SET_VALUE,
            {ATTR_ENTITY_ID: SETPOINT, ATTR_VALUE: 55.5},
            blocking=True,
        )

    assert raised.value.translation_key == "command_rejected"
    assert fake_gateway.writes() == []


async def test_write_the_gateway_rejects(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    await setup_integration()
    fake_gateway.reject_writes(True)

    with pytest.raises(HomeAssistantError) as raised:
        await hass.services.async_call(
            "number",
            SERVICE_SET_VALUE,
            {ATTR_ENTITY_ID: SETPOINT, ATTR_VALUE: 55.0},
            blocking=True,
        )

    assert raised.value.translation_domain == DOMAIN
    assert raised.value.translation_key == "write_failed"
    assert "rejected" in str(raised.value)
    assert state_of(hass, SETPOINT) == "50.0"


async def test_number_writes_without_float_noise(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    """1.1 * 50 is 55.00000000000001 as a float; the step (1) says 55."""
    await setup_integration()

    await hass.services.async_call(
        "number",
        SERVICE_SET_VALUE,
        {ATTR_ENTITY_ID: SETPOINT, ATTR_VALUE: 1.1 * 50},
        blocking=True,
    )

    assert [(i, v) for _, i, v in written(fake_gateway)] == [(DHW_SET_POINT[1], 550)]
    assert state_of(hass, SETPOINT) == "55.0"


@pytest.mark.parametrize(
    ("value", "step", "payload"),
    [
        (55.00000000000001, 1.0, "55"),
        (-1.4999999999999998, 0.5, "-1.5"),
        (0.30000000000000004, 0.1, "0.3"),
        (55.5, 1.0, "55.5"),
        (1.3, 0.5, "1.3"),
        (22.0, None, "22"),
        (22.5, None, "22.5"),
    ],
)
def test_format_number(value: float, step: float | None, payload: str) -> None:
    assert format_number(value, step) == payload
