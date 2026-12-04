"""Entities: mapping from the library's descriptions, push updates and availability."""

from __future__ import annotations

from homeassistant.const import (
    ATTR_DEVICE_CLASS,
    ATTR_FRIENDLY_NAME,
    ATTR_UNIT_OF_MEASUREMENT,
    STATE_UNAVAILABLE,
    STATE_UNKNOWN,
)
from homeassistant.core import HomeAssistant
from homeassistant.helpers import device_registry as dr, entity_registry as er
from homeassistant.helpers.entity import EntityCategory
import pytest
from pytest_homeassistant_custom_component.common import MockConfigEntry
from wism.testing import FakeGateway

from custom_components.wism.const import DOMAIN

from .conftest import (
    BOILER_WATER_TEMPERATURE,
    BURNER,
    BURNER_STATUS,
    DHW_STATUS,
    IDENTITY,
    MIXER_FLOW_TEMPERATURE,
    ONE_TIME_DHW,
    SetupIntegration,
    until,
)

WATER = "sensor.heating_appliance_boiler_water_temperature"
STATUS = "sensor.heating_appliance_burner_status"
BURNER_ON = "binary_sensor.heating_appliance_burner"
DHW_STATE = "sensor.dhw_dhw_status"
SETPOINT = "number.dhw_set_dhw_temperature_adjusted"
PROGRAM = "select.dhw_prog_select"
ONE_TIME = "switch.bm_2_programming_unit_0_1x_dhw"
MIXER = "sensor.circuit_with_mixer_1_flow_temperature"


def state_of(hass: HomeAssistant, entity_id: str) -> str:
    state = hass.states.get(entity_id)
    assert state is not None, entity_id
    return state.state


async def test_initial_states(
    hass: HomeAssistant, setup_integration: SetupIntegration
) -> None:
    await setup_integration()

    water = hass.states.get(WATER)
    assert water is not None
    assert water.state == "45.3"
    assert water.attributes[ATTR_UNIT_OF_MEASUREMENT] == "°C"
    assert water.attributes[ATTR_DEVICE_CLASS] == "temperature"
    assert water.attributes["state_class"] == "measurement"

    status = hass.states.get(STATUS)
    assert status is not None
    # Option lists show keys; Home Assistant labels them in its language.
    assert status.state == "on"
    assert status.attributes[ATTR_DEVICE_CLASS] == "enum"
    assert status.attributes["options"][:3] == ["off", "nc_contact", "pre_flush"]

    assert state_of(hass, BURNER_ON) == "on"
    assert state_of(hass, ONE_TIME) == "off"

    setpoint = hass.states.get(SETPOINT)
    assert setpoint is not None
    assert setpoint.state == "50.0"
    assert setpoint.attributes["min"] == 25.0
    assert setpoint.attributes["max"] == 65.0
    assert setpoint.attributes["step"] == 1.0
    assert setpoint.attributes["mode"] == "box"
    assert setpoint.attributes[ATTR_UNIT_OF_MEASUREMENT] == "°C"

    program = hass.states.get(PROGRAM)
    assert program is not None
    assert program.state == "auto"
    assert program.attributes["options"] == ["standby", "auto", "permanent"]

    # Served, but the fake has no value for it.
    assert state_of(hass, MIXER) == STATE_UNKNOWN


async def test_numbers_have_no_device_class(
    hass: HomeAssistant, setup_integration: SetupIntegration
) -> None:
    """With one, Home Assistant would convert to the user's units, off the WOLF step."""
    await setup_integration()

    setpoint = hass.states.get(SETPOINT)
    assert setpoint is not None
    assert ATTR_DEVICE_CLASS not in setpoint.attributes
    for state in hass.states.async_all("number"):
        assert ATTR_DEVICE_CLASS not in state.attributes, state.entity_id


async def test_repeated_option_texts_get_distinct_keys(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    """WOLF uses "ON" for keys 5 and 10 of the hot water status, for example."""
    await setup_integration()

    status = hass.states.get(DHW_STATE)
    assert status is not None
    options = status.attributes["options"]
    assert len(options) == len(set(options))
    assert "on_5" in options
    assert "on_10" in options
    assert "standby" in options
    assert status.state == "ready_no_charge_6"

    fake_gateway.set_value(*DHW_STATUS, 10)
    await until(hass, lambda: state_of(hass, DHW_STATE) == "on_10")


async def test_entity_registry_metadata(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    entity_registry: er.EntityRegistry,
) -> None:
    await setup_integration(expert=True)

    setpoint = entity_registry.async_get(SETPOINT)
    assert setpoint is not None
    assert setpoint.unique_id == f"{IDENTITY}_wwsystem_bm_2_0_350009"
    assert setpoint.original_name == "Set DHW temperature, adjusted"
    assert setpoint.translation_key == "set_dhw_temperature_adjusted"
    assert setpoint.disabled_by is None

    # Installer parameters: configuration or diagnostic, disabled by default.
    hysteresis_id = entity_registry.async_get_entity_id(
        "number", DOMAIN, f"{IDENTITY}_cgb_2_1_180113"
    )
    assert hysteresis_id is not None
    hysteresis = entity_registry.async_get(hysteresis_id)
    assert hysteresis is not None
    assert hysteresis.entity_category is EntityCategory.CONFIG
    assert hysteresis.disabled_by is er.RegistryEntryDisabler.INTEGRATION

    flue_gas_id = entity_registry.async_get_entity_id(
        "sensor", DOMAIN, f"{IDENTITY}_cgb_2_1_180054"
    )
    assert flue_gas_id is not None
    flue_gas = entity_registry.async_get(flue_gas_id)
    assert flue_gas is not None
    assert flue_gas.entity_category is EntityCategory.DIAGNOSTIC
    assert flue_gas.disabled_by is er.RegistryEntryDisabler.INTEGRATION


async def test_entity_ids_are_english_and_names_follow_home_assistant(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    entity_registry: er.EntityRegistry,
    device_registry: dr.DeviceRegistry,
) -> None:
    """Entity ids stay the same in every language, so automations keep working."""
    hass.config.language = "de"
    entry = await setup_integration(expert=True)

    water = hass.states.get(WATER)
    assert water is not None
    assert water.attributes[ATTR_FRIENDLY_NAME] == "Heizgerät Kesseltemperatur"
    party = hass.states.get("select.bm_2_programming_unit_0_party_mode")
    assert party is not None
    assert party.attributes[ATTR_FRIENDLY_NAME] == "Bedienmodul BM-2 0 Partymodus"
    assert party.attributes["options"] == ["deactivated", "activated"]
    # Installer parameters show their service code in every language.
    hysteresis = entity_registry.async_get(
        "number.heating_appliance_burner_switching_differential_hg01"
    )
    assert hysteresis is not None
    assert hysteresis.unique_id == f"{IDENTITY}_cgb_2_1_180113"
    assert hysteresis.original_name == "Schaltdifferenz Brenner (HG01)"
    assert hysteresis.translation_key == "burner_switching_differential_code"
    device = device_registry.async_get(hysteresis.device_id or "")
    assert device is not None
    assert device.name == "Heizgerät"

    # Home Assistant's language changed: names follow on the next reload, ids stay.
    hass.config.language = "en"
    assert await hass.config_entries.async_reload(entry.entry_id)
    await until(hass, lambda: entry.runtime_data.hub.online)
    water = hass.states.get(WATER)
    assert water is not None
    assert (
        water.attributes[ATTR_FRIENDLY_NAME]
        == "Heating appliance Boiler water temperature"
    )
    device = device_registry.async_get(hysteresis.device_id or "")
    assert device is not None
    assert device.name == "Heating appliance"


async def test_push_updates_reach_entities(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    await setup_integration()

    fake_gateway.set_value(*BOILER_WATER_TEMPERATURE, 470)
    fake_gateway.set_value(*BURNER_STATUS, 0)
    fake_gateway.set_value(*BURNER, 16)
    fake_gateway.set_value(*ONE_TIME_DHW, 1)

    await until(
        hass,
        lambda: (
            (
                state_of(hass, WATER),
                state_of(hass, STATUS),
                state_of(hass, BURNER_ON),
                state_of(hass, ONE_TIME),
            )
            == ("47", "off", "off", "on")
        ),
    )


async def test_mixer_values_arrive_by_push(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    """Every value is subscribed, including those the official client polls."""
    await setup_integration()

    fake_gateway.set_value(*MIXER_FLOW_TEMPERATURE, 382)

    await until(hass, lambda: state_of(hass, MIXER) == "38.2", timeout=10)


async def test_on_off_value_that_is_neither_is_unknown(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    """The library hands over an on/off value other than 0 and 1 as a number."""
    await setup_integration()

    fake_gateway.set_value(*ONE_TIME_DHW, 2)

    await until(hass, lambda: state_of(hass, ONE_TIME) == STATE_UNKNOWN)


async def test_unknown_option_key_is_unknown(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    await setup_integration()

    fake_gateway.set_value(*BURNER_STATUS, 99)

    await until(hass, lambda: state_of(hass, STATUS) == STATE_UNKNOWN)


async def test_availability_follows_online(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
    caplog: pytest.LogCaptureFixture,
) -> None:
    entry = await setup_integration()
    hub = entry.runtime_data.hub

    # Offline until the fake answers again; the library reconnects on its own.
    fake_gateway.set_unreachable(True)
    fake_gateway.disconnect()
    await until(hass, lambda: state_of(hass, WATER) == STATE_UNAVAILABLE)
    assert state_of(hass, SETPOINT) == STATE_UNAVAILABLE
    assert not hub.online

    fake_gateway.set_unreachable(False)
    await until(hass, lambda: state_of(hass, WATER) == "45.3")
    assert state_of(hass, SETPOINT) == "50.0"

    # Logged once each way, not on every failed reconnect.
    messages = [r.getMessage() for r in caplog.records]
    assert messages.count("Gateway WOLF ISM7 is unavailable") == 1
    assert messages.count("Gateway WOLF ISM7 is available again") == 1


async def test_entities_unavailable_until_first_read(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    config_entry: MockConfigEntry,
) -> None:
    fake_gateway.hold_subscriptions(True)
    config_entry.add_to_hass(hass)
    assert await hass.config_entries.async_setup(config_entry.entry_id)
    await hass.async_block_till_done()

    assert state_of(hass, WATER) == STATE_UNAVAILABLE

    fake_gateway.hold_subscriptions(False)
    await until(hass, lambda: state_of(hass, WATER) == "45.3")


async def test_read_only_mode_uses_read_only_platforms(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    entity_registry: er.EntityRegistry,
) -> None:
    await setup_integration(read_only=True)

    assert hass.states.async_all("number") == []
    assert hass.states.async_all("select") == []
    assert hass.states.async_all("switch") == []

    setpoint = hass.states.get("sensor.dhw_set_dhw_temperature_adjusted")
    assert setpoint is not None
    assert setpoint.state == "50"
    assert setpoint.attributes[ATTR_UNIT_OF_MEASUREMENT] == "°C"
    # A setting, not a measurement: no long-term statistics.
    assert "state_class" not in setpoint.attributes
    program = hass.states.get("sensor.dhw_prog_select")
    assert program is not None
    assert program.state == "auto"
    assert program.attributes["options"] == ["standby", "auto", "permanent"]
    assert state_of(hass, "binary_sensor.bm_2_programming_unit_0_1x_dhw") == "off"
