"""Entities: mapping from the library's descriptions, push updates and availability."""

from __future__ import annotations

from decimal import Decimal

from homeassistant.const import (
    ATTR_UNIT_OF_MEASUREMENT,
    STATE_UNAVAILABLE,
    STATE_UNKNOWN,
)
from homeassistant.core import HomeAssistant
from homeassistant.helpers import entity_registry as er
from homeassistant.helpers.entity import EntityCategory

from custom_components.wism.const import DOMAIN

from . import fake_wism
from .conftest import IDENTITY, ConnectRecorder, SetupIntegration

FLOW = "sensor.heat_generator_flow_temperature"
STATUS = "sensor.heat_generator_operating_state"
BURNER = "binary_sensor.heat_generator_burner"
MAINTENANCE = "sensor.heat_generator_maintenance_date"
SETPOINT = "number.control_module_room_set_point"
PROGRAM = "select.control_module_program"
ECO = "switch.control_module_eco_mode"
MIXER = "sensor.mixer_circuit_1_mixer_temperature"


async def test_initial_states(
    hass: HomeAssistant, setup_integration: SetupIntegration
) -> None:
    await setup_integration()

    flow = hass.states.get(FLOW)
    assert flow is not None
    assert flow.state == "45.3"
    assert flow.attributes[ATTR_UNIT_OF_MEASUREMENT] == "°C"
    assert flow.attributes["device_class"] == "temperature"
    assert flow.attributes["state_class"] == "measurement"

    status = hass.states.get(STATUS)
    assert status is not None
    assert status.state == "Heating"
    assert status.attributes["options"] == ["Off", "Heating"]

    assert hass.states.get(BURNER).state == "on"
    assert hass.states.get(MAINTENANCE).state == "2026-11-02"

    setpoint = hass.states.get(SETPOINT)
    assert setpoint.state == "21.5"
    assert setpoint.attributes["min"] == 5.0
    assert setpoint.attributes["max"] == 30.0
    assert setpoint.attributes["step"] == 0.5
    assert setpoint.attributes["mode"] == "box"

    program = hass.states.get(PROGRAM)
    assert program.state == "Automatic"
    assert program.attributes["options"] == ["Standby", "Automatic", "Heating"]

    assert hass.states.get(ECO).state == "off"
    assert hass.states.get(MIXER).state == STATE_UNKNOWN


async def test_entity_registry_metadata(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    entity_registry: er.EntityRegistry,
) -> None:
    await setup_integration(expert=True)

    setpoint = entity_registry.async_get(SETPOINT)
    assert setpoint is not None
    assert setpoint.unique_id == f"{IDENTITY}_bm_2_0_5112"
    assert setpoint.entity_category is EntityCategory.CONFIG
    assert setpoint.original_name == "Room set point"
    assert setpoint.translation_key is None

    starts_id = entity_registry.async_get_entity_id(
        "sensor", DOMAIN, f"{IDENTITY}_cgb_2_0_3400"
    )
    starts = entity_registry.async_get(starts_id)
    assert starts.disabled_by is er.RegistryEntryDisabler.INTEGRATION
    assert starts.entity_category is EntityCategory.DIAGNOSTIC


async def test_names_in_configured_language(
    hass: HomeAssistant, setup_integration: SetupIntegration
) -> None:
    await setup_integration(language="de")

    assert hass.states.get("sensor.warmeerzeuger_vorlauftemperatur").state == "45.3"
    assert hass.states.get("select.bedienmodul_programmwahl").attributes["options"] == [
        "Standby",
        "Automatik",
        "Heizbetrieb",
    ]


async def test_push_updates_reach_entities(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
) -> None:
    await setup_integration()
    gateway = wism_connect.gateway

    gateway.push(
        fake_wism.Change("cgb_2_0", "3101", Decimal("47.0")),
        fake_wism.Change("cgb_2_0", "3200", 0),
        fake_wism.Change("bm_2_0", "5114", True),
        fake_wism.Change("mk_bm_2_1", "6101", Decimal("38.25")),
    )
    await hass.async_block_till_done()

    assert hass.states.get(FLOW).state == "47.0"
    assert hass.states.get(STATUS).state == "Off"
    assert hass.states.get(ECO).state == "on"
    assert hass.states.get(MIXER).state == "38.25"

    gateway.push(fake_wism.Change("cgb_2_0", "3101", None))
    await hass.async_block_till_done()
    assert hass.states.get(FLOW).state == STATE_UNKNOWN


async def test_unknown_option_key_is_unknown(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
) -> None:
    await setup_integration()

    wism_connect.gateway.push(
        fake_wism.Change("cgb_2_0", "3200", 9), fake_wism.Change("bm_2_0", "5113", 9)
    )
    await hass.async_block_till_done()

    assert hass.states.get(STATUS).state == STATE_UNKNOWN
    assert hass.states.get(PROGRAM).state == STATE_UNKNOWN


async def test_changes_for_unknown_entities_are_ignored(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
) -> None:
    await setup_integration()

    wism_connect.gateway.push(
        fake_wism.Change("cgb_2_0", "9999", 1),
        fake_wism.Change("cgb_2_0", "3101", Decimal("50")),
    )
    await hass.async_block_till_done()

    assert hass.states.get(FLOW).state == "50"


async def test_availability_follows_online(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
) -> None:
    await setup_integration()
    gateway = wism_connect.gateway

    gateway.set_online(False)
    await hass.async_block_till_done()
    assert hass.states.get(FLOW).state == STATE_UNAVAILABLE
    assert hass.states.get(SETPOINT).state == STATE_UNAVAILABLE

    gateway.set_online(True)
    await hass.async_block_till_done()
    assert hass.states.get(FLOW).state == "45.3"
    assert hass.states.get(SETPOINT).state == "21.5"


async def test_read_only_mode_uses_read_only_platforms(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    entity_registry: er.EntityRegistry,
) -> None:
    await setup_integration(read_only=True)

    assert hass.states.get(SETPOINT) is None
    assert hass.states.get(PROGRAM) is None
    assert hass.states.get(ECO) is None

    setpoint = hass.states.get("sensor.control_module_room_set_point")
    assert setpoint.state == "21.5"
    assert setpoint.attributes[ATTR_UNIT_OF_MEASUREMENT] == "°C"
    # Sensors cannot be configuration entities in Home Assistant.
    assert (
        entity_registry.async_get(
            "sensor.control_module_room_set_point"
        ).entity_category
        is EntityCategory.DIAGNOSTIC
    )
    program = hass.states.get("sensor.control_module_program")
    assert program.state == "Automatic"
    assert program.attributes["options"] == ["Standby", "Automatic", "Heating"]
    assert hass.states.get("binary_sensor.control_module_eco_mode").state == "off"
