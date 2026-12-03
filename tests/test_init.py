"""Setup, unload, retries, reauth and the push hub's lifecycle."""

from __future__ import annotations

from freezegun.api import FrozenDateTimeFactory
from homeassistant.config_entries import SOURCE_REAUTH, ConfigEntryState
from homeassistant.const import EVENT_HOMEASSISTANT_STOP
from homeassistant.core import HomeAssistant
from homeassistant.exceptions import ConfigEntryNotReady
from homeassistant.helpers import (
    device_registry as dr,
    entity_registry as er,
    issue_registry as ir,
)
import pytest
from pytest_homeassistant_custom_component.common import (
    MockConfigEntry,
    async_fire_time_changed,
)

from custom_components.wism import (
    async_remove_config_entry_device,
    async_setup_entry,
)
from custom_components.wism.const import DOMAIN

from . import fake_wism
from .conftest import HOST, IDENTITY, PASSWORD, ConnectRecorder, SetupIntegration


async def test_setup_and_unload(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
) -> None:
    entry = await setup_integration()

    assert entry.state is ConfigEntryState.LOADED
    gateway = wism_connect.gateway
    assert wism_connect.calls == [
        {"host": HOST, "password": PASSWORD, "port": 9092, "timeout": 30.0}
    ]
    assert gateway.detect_calls[0]["language"] == "en"
    assert gateway.detect_calls[0]["expert"] is False
    assert gateway.detect_calls[0]["catalog"] == fake_wism.Catalog()
    assert gateway.start_calls[0]["poll_interval"] == 60
    assert gateway._consumers == 1

    assert await hass.config_entries.async_unload(entry.entry_id)
    await hass.async_block_till_done()

    assert entry.state is ConfigEntryState.NOT_LOADED
    assert gateway.close_count >= 1


@pytest.mark.parametrize(
    ("language", "expected"), [("de", "de"), ("de-CH", "de"), ("fr", "en")]
)
async def test_language_follows_home_assistant(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
    language: str,
    expected: str,
) -> None:
    hass.config.language = language

    await setup_integration()

    assert wism_connect.gateway.detect_calls[0]["language"] == expected


async def test_configured_language_missing_from_catalog_falls_back(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
) -> None:
    hass.config.language = "de"

    await setup_integration(language="xx")

    assert wism_connect.gateway.detect_calls[0]["language"] == "de"


async def test_configured_language_wins(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
) -> None:
    hass.config.language = "en"

    await setup_integration(language="de")

    assert wism_connect.gateway.detect_calls[0]["language"] == "de"


@pytest.mark.parametrize(
    ("error", "translation_key"),
    [
        (fake_wism.GatewayUnreachable("timeout", retry_after=30.0), "cannot_connect"),
        (fake_wism.LogonRefused("busy", retry_after=300.0), "already_connected"),
        (fake_wism.TlsError("handshake", retry_after=600.0), "cannot_connect"),
    ],
)
async def test_setup_not_ready_passes_library_backoff(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    config_entry: MockConfigEntry,
    error: fake_wism.WismError,
    translation_key: str,
) -> None:
    config_entry.add_to_hass(hass)
    wism_connect.error = error

    with pytest.raises(ConfigEntryNotReady) as raised:
        await async_setup_entry(hass, config_entry)  # type: ignore[arg-type]

    assert raised.value.retry_after == error.retry_after
    assert raised.value.translation_key == translation_key


async def test_setup_retry_state(
    hass: HomeAssistant, wism_connect: ConnectRecorder, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)
    wism_connect.error = fake_wism.GatewayUnreachable("timeout")

    await hass.config_entries.async_setup(config_entry.entry_id)

    assert config_entry.state is ConfigEntryState.SETUP_RETRY


async def test_busy_gateway_raises_repair_issue_until_setup_works(
    hass: HomeAssistant, wism_connect: ConnectRecorder, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)
    wism_connect.error = fake_wism.LogonRefused("busy")
    issues = ir.async_get(hass)

    await hass.config_entries.async_setup(config_entry.entry_id)

    issue = issues.async_get_issue(DOMAIN, f"already_connected_{config_entry.entry_id}")
    assert issue is not None
    assert issue.translation_key == "already_connected"
    assert issue.severity is ir.IssueSeverity.WARNING

    wism_connect.error = None
    await hass.config_entries.async_reload(config_entry.entry_id)
    await hass.async_block_till_done()

    assert config_entry.state is ConfigEntryState.LOADED
    assert (
        issues.async_get_issue(DOMAIN, f"already_connected_{config_entry.entry_id}")
        is None
    )


async def test_invalid_credentials_start_reauth(
    hass: HomeAssistant, wism_connect: ConnectRecorder, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)
    wism_connect.error = fake_wism.LogonRefused("invalid_credentials", retry_after=3600)

    await hass.config_entries.async_setup(config_entry.entry_id)
    await hass.async_block_till_done()

    assert config_entry.state is ConfigEntryState.SETUP_ERROR
    flows = hass.config_entries.flow.async_progress_by_handler(DOMAIN)
    assert [flow["context"]["source"] for flow in flows] == [SOURCE_REAUTH]


async def test_other_gateway_at_address_is_not_used(
    hass: HomeAssistant, wism_connect: ConnectRecorder, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)
    wism_connect.configure = lambda gw: setattr(
        gw, "info", fake_wism.GatewayInfo(identity="ffeeddccbbaa")
    )

    with pytest.raises(ConfigEntryNotReady) as raised:
        await async_setup_entry(hass, config_entry)  # type: ignore[arg-type]

    assert raised.value.translation_key == "wrong_gateway"
    assert wism_connect.gateway.close_count == 1
    assert wism_connect.gateway.detect_calls == []


async def test_detection_failure_closes_session(
    hass: HomeAssistant, wism_connect: ConnectRecorder, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)
    wism_connect.configure = lambda gw: setattr(
        gw, "detect_error", fake_wism.GatewayError("no answer", retry_after=60.0)
    )

    with pytest.raises(ConfigEntryNotReady) as raised:
        await async_setup_entry(hass, config_entry)  # type: ignore[arg-type]

    assert raised.value.translation_key == "cannot_connect"
    assert raised.value.retry_after == 60.0
    assert wism_connect.gateway.close_count == 1


async def test_stop_closes_session(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
) -> None:
    await setup_integration()

    hass.bus.async_fire(EVENT_HOMEASSISTANT_STOP)
    await hass.async_block_till_done()

    assert wism_connect.gateway.close_count == 1


async def test_runtime_invalid_credentials_start_reauth(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
) -> None:
    entry = await setup_integration()

    wism_connect.gateway.fail(fake_wism.LogonRefused("invalid_credentials"))
    await hass.async_block_till_done()

    flows = hass.config_entries.flow.async_progress_by_handler(DOMAIN)
    assert [flow["context"]["source"] for flow in flows] == [SOURCE_REAUTH]
    assert flows[0]["context"]["entry_id"] == entry.entry_id
    assert hass.states.get("sensor.heat_generator_flow_temperature").state == (
        "unavailable"
    )


@pytest.mark.parametrize(
    ("error", "delay"),
    [
        (fake_wism.GatewayError("session lost"), 60),
        (fake_wism.GatewayError("busy", retry_after=300.0), 300),
        (fake_wism.LogonRefused("busy", retry_after=120.0), 120),
        (RuntimeError("bug in the library"), 60),
    ],
)
async def test_runtime_failure_reloads_after_backoff(
    hass: HomeAssistant,
    freezer: FrozenDateTimeFactory,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
    error: BaseException,
    delay: int,
) -> None:
    """A session the library gave up on is reloaded, but never in a tight loop."""
    entry = await setup_integration()
    first = wism_connect.gateway

    first.fail(error)
    await hass.async_block_till_done()

    assert hass.states.get("sensor.heat_generator_flow_temperature").state == (
        "unavailable"
    )
    freezer.tick(delay - 1)
    async_fire_time_changed(hass)
    await hass.async_block_till_done()
    assert len(wism_connect.gateways) == 1

    freezer.tick(2)
    async_fire_time_changed(hass)
    await hass.async_block_till_done()

    assert entry.state is ConfigEntryState.LOADED
    assert len(wism_connect.gateways) == 2
    assert first.close_count >= 1


async def test_pending_reload_is_cancelled_on_unload(
    hass: HomeAssistant,
    freezer: FrozenDateTimeFactory,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
) -> None:
    entry = await setup_integration()
    wism_connect.gateway.fail(fake_wism.GatewayError("session lost"))
    await hass.async_block_till_done()

    assert await hass.config_entries.async_unload(entry.entry_id)
    freezer.tick(3600)
    async_fire_time_changed(hass)
    await hass.async_block_till_done()

    assert entry.state is ConfigEntryState.NOT_LOADED
    assert len(wism_connect.gateways) == 1


async def test_devices_and_hub(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    device_registry: dr.DeviceRegistry,
) -> None:
    entry = await setup_integration()

    hub = device_registry.async_get_device_by_identifier(
        (DOMAIN, IDENTITY), entry.entry_id
    )
    assert hub is not None
    assert hub.manufacturer == "WOLF"
    assert hub.model == "ISM7"
    assert hub.sw_version == "1.2.3"
    assert hub.config_entry_id == entry.entry_id

    boiler = device_registry.async_get_device_by_identifier(
        (DOMAIN, f"{IDENTITY}_cgb_2_0"), entry.entry_id
    )
    assert boiler is not None
    assert boiler.name == "Heat generator"
    assert boiler.model == "CGB-2"
    assert boiler.sw_version == "2.10"
    assert boiler.via_device_id == hub.id

    control = device_registry.async_get_device_by_identifier(
        (DOMAIN, f"{IDENTITY}_bm_2_0"), entry.entry_id
    )
    mixer = device_registry.async_get_device_by_identifier(
        (DOMAIN, f"{IDENTITY}_mk_bm_2_1"), entry.entry_id
    )
    assert control is not None
    assert mixer is not None
    assert mixer.via_device_id == control.id


async def test_read_only_switch_replaces_entities(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
    entity_registry: er.EntityRegistry,
) -> None:
    """Toggling read-only moves writable parameters between platforms, no leftovers."""
    entry = await setup_integration()
    unique_id = f"{IDENTITY}_bm_2_0_5112"
    assert entity_registry.async_get_entity_id("number", DOMAIN, unique_id)

    hass.config_entries.async_update_entry(entry, options={"read_only": True})
    await hass.config_entries.async_reload(entry.entry_id)
    await hass.async_block_till_done()

    assert entity_registry.async_get_entity_id("number", DOMAIN, unique_id) is None
    assert entity_registry.async_get_entity_id("sensor", DOMAIN, unique_id)


async def test_expert_off_removes_installer_parameters(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    entity_registry: er.EntityRegistry,
) -> None:
    entry = await setup_integration(expert=True)
    unique_id = f"{IDENTITY}_cgb_2_0_3400"
    assert entity_registry.async_get_entity_id("sensor", DOMAIN, unique_id)

    hass.config_entries.async_update_entry(entry, options={"expert": False})
    await hass.config_entries.async_reload(entry.entry_id)
    await hass.async_block_till_done()

    assert entity_registry.async_get_entity_id("sensor", DOMAIN, unique_id) is None


async def test_undetected_device_keeps_its_entities(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    setup_integration: SetupIntegration,
    entity_registry: er.EntityRegistry,
) -> None:
    """A device missing from one detection is not wiped with its customizations."""
    entry = await setup_integration()
    unique_id = f"{IDENTITY}_mk_bm_2_1_6101"
    assert entity_registry.async_get_entity_id("sensor", DOMAIN, unique_id)

    def without_mixer(gw: fake_wism.FakeGateway) -> None:
        async def detect(
            catalog: fake_wism.Catalog, *, language: str, expert: bool
        ) -> fake_wism.Installation:
            full = fake_wism.build_installation(language, expert)
            return fake_wism.Installation(devices=full.devices[:2])

        gw.detect = detect  # type: ignore[method-assign]

    wism_connect.configure = without_mixer
    await hass.config_entries.async_reload(entry.entry_id)
    await hass.async_block_till_done()

    assert entity_registry.async_get_entity_id("sensor", DOMAIN, unique_id)


async def test_only_undetected_devices_can_be_removed(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    device_registry: dr.DeviceRegistry,
) -> None:
    entry = await setup_integration()
    boiler = device_registry.async_get_device_by_identifier(
        (DOMAIN, f"{IDENTITY}_cgb_2_0"), entry.entry_id
    )
    hub = device_registry.async_get_device_by_identifier(
        (DOMAIN, IDENTITY), entry.entry_id
    )
    gone = device_registry.async_get_or_create(
        config_entry_id=entry.entry_id, identifiers={(DOMAIN, f"{IDENTITY}_mm_9")}
    )

    assert not await async_remove_config_entry_device(hass, entry, boiler)
    assert not await async_remove_config_entry_device(hass, entry, hub)
    assert await async_remove_config_entry_device(hass, entry, gone)
