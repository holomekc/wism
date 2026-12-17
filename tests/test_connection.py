"""The gateway connection: connectivity sensor, repair issue while offline, diagnostics."""

from __future__ import annotations

from freezegun.api import FrozenDateTimeFactory
from homeassistant.components.binary_sensor import BinarySensorDeviceClass
from homeassistant.const import ATTR_DEVICE_CLASS, STATE_OFF, STATE_ON
from homeassistant.core import HomeAssistant
from homeassistant.helpers import (
    device_registry as dr,
    entity_registry as er,
    issue_registry as ir,
)
from homeassistant.helpers.entity import EntityCategory
from pytest_homeassistant_custom_component.common import async_fire_time_changed
from wism.testing import FakeGateway

from custom_components.wism.const import DOMAIN, OFFLINE_ISSUE_DELAY

from .conftest import IDENTITY, SetupIntegration, until
from .test_entities import WATER, state_of

CONNECTIVITY = "binary_sensor.wolf_ism7_connectivity"


async def test_the_gateway_has_a_connectivity_sensor(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    entity_registry: er.EntityRegistry,
    device_registry: dr.DeviceRegistry,
) -> None:
    await setup_integration()

    state = hass.states.get(CONNECTIVITY)
    assert state is not None
    assert state.state == STATE_ON
    assert state.attributes[ATTR_DEVICE_CLASS] == BinarySensorDeviceClass.CONNECTIVITY
    # Nothing to explain while connected.
    assert "reason" not in state.attributes
    registered = entity_registry.async_get(CONNECTIVITY)
    assert registered is not None
    assert registered.unique_id == f"{IDENTITY}_connectivity"
    assert registered.entity_category is EntityCategory.DIAGNOSTIC
    device = device_registry.async_get(registered.device_id or "")
    assert device is not None
    assert device.identifiers == {(DOMAIN, IDENTITY)}


async def test_the_connectivity_sensor_tells_why_and_stays_available(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    await setup_integration()

    fake_gateway.set_unreachable(True)
    fake_gateway.disconnect()
    await until(
        hass,
        lambda: (
            (state := hass.states.get(CONNECTIVITY)) is not None
            and state.attributes.get("reason") == "unreachable"
        ),
    )
    state = hass.states.get(CONNECTIVITY)
    assert state is not None
    assert state.state == STATE_OFF
    assert "unreachable" in state.attributes["error"]
    assert state.attributes["next_attempt"] is not None
    assert state_of(hass, WATER) == "unavailable"

    fake_gateway.set_unreachable(False)
    await until(hass, lambda: state_of(hass, CONNECTIVITY) == STATE_ON)
    state = hass.states.get(CONNECTIVITY)
    assert state is not None
    assert "reason" not in state.attributes


async def test_a_long_outage_raises_a_repair_issue_until_the_gateway_is_back(
    hass: HomeAssistant,
    freezer: FrozenDateTimeFactory,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
    issue_registry: ir.IssueRegistry,
) -> None:
    entry = await setup_integration()
    issue_id = f"gateway_offline_{entry.entry_id}"

    fake_gateway.set_unreachable(True)
    fake_gateway.disconnect()
    await until(hass, lambda: entry.runtime_data.hub.connection.reason == "unreachable")
    freezer.tick(OFFLINE_ISSUE_DELAY.total_seconds() - 1)
    async_fire_time_changed(hass)
    await hass.async_block_till_done()
    assert issue_registry.async_get_issue(DOMAIN, issue_id) is None

    freezer.tick(2)
    async_fire_time_changed(hass)
    await hass.async_block_till_done()
    issue = issue_registry.async_get_issue(DOMAIN, issue_id)
    assert issue is not None
    assert issue.translation_key == "gateway_offline"
    assert issue.severity is ir.IssueSeverity.ERROR
    assert issue.translation_placeholders is not None
    assert issue.translation_placeholders["title"] == "WOLF ISM7"
    assert "unreachable" in issue.translation_placeholders["error"]

    fake_gateway.set_unreachable(False)
    await until(hass, lambda: entry.runtime_data.hub.online)
    assert issue_registry.async_get_issue(DOMAIN, issue_id) is None


async def test_a_short_outage_raises_no_repair_issue(
    hass: HomeAssistant,
    freezer: FrozenDateTimeFactory,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
    issue_registry: ir.IssueRegistry,
) -> None:
    entry = await setup_integration()

    fake_gateway.disconnect()
    await until(hass, lambda: not entry.runtime_data.hub.online)
    await until(hass, lambda: entry.runtime_data.hub.online)
    freezer.tick(OFFLINE_ISSUE_DELAY.total_seconds() + 1)
    async_fire_time_changed(hass)
    await hass.async_block_till_done()

    assert not [i for i in issue_registry.issues.values() if i.domain == DOMAIN]


async def test_unloading_raises_no_repair_issue(
    hass: HomeAssistant,
    freezer: FrozenDateTimeFactory,
    setup_integration: SetupIntegration,
    issue_registry: ir.IssueRegistry,
) -> None:
    entry = await setup_integration()

    assert await hass.config_entries.async_unload(entry.entry_id)
    freezer.tick(OFFLINE_ISSUE_DELAY.total_seconds() + 1)
    async_fire_time_changed(hass)
    await hass.async_block_till_done()

    assert not [i for i in issue_registry.issues.values() if i.domain == DOMAIN]
