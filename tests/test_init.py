"""Setup, unload, retries, reauth, repairs and the push hub's lifecycle."""

from __future__ import annotations

import asyncio
from collections.abc import AsyncIterator, Callable
from typing import Any
from unittest.mock import AsyncMock, MagicMock, patch

from freezegun.api import FrozenDateTimeFactory
from homeassistant.config_entries import SOURCE_REAUTH, ConfigEntryState
from homeassistant.const import EVENT_HOMEASSISTANT_STOP, STATE_UNAVAILABLE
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
import wism
from wism.testing import FakeGateway

from custom_components.wism import (
    async_remove_config_entry_device,
    async_setup_entry,
)
from custom_components.wism.const import (
    CONF_FAST_SAMPLING,
    CONF_IDENTITIES,
    CONF_LANGUAGE,
    CONF_MEASURED_SAMPLING,
    CONF_SAMPLING_OVERRIDES,
    CONF_SLOW_SAMPLING,
    DOMAIN,
    LANGUAGE_HOME_ASSISTANT,
)
from custom_components.wism.gateway import async_connect, async_get_catalog
from custom_components.wism.helpers import (
    async_close_quietly,
    async_create_wrong_gateway_issue,
)

from .conftest import (
    BOILER_WATER_TEMPERATURE,
    DHW_SET_POINT,
    ENTRY_DATA,
    HOST,
    IDENTITY,
    MIXER_FLOW_TEMPERATURE,
    PASSWORD,
    PORT,
    SetupIntegration,
    until,
)
from .test_entities import MIXER, WATER, state_of


def closed(fake: FakeGateway) -> Callable[[], bool]:
    """No session to the fake is open any more."""
    return lambda: fake.stats()["open"] == 0


class SessionProxy:
    """The real session with `changes()` replaced.

    For the paths the library never takes, but the integration must survive: a change
    stream that ends without `close()`, or fails with an unexpected error.
    """

    def __init__(self, gateway: wism.Gateway, changes: AsyncIterator[Any]) -> None:
        self._gateway = gateway
        self._changes = changes

    def __getattr__(self, name: str) -> Any:
        return getattr(self._gateway, name)

    def changes(self) -> AsyncIterator[Any]:
        return self._changes


def spy_close(module: str) -> Any:
    """Records the integration's own closes; the library would also close a dropped session."""
    return patch(f"{module}.async_close_quietly", wraps=async_close_quietly)


def patch_connect(
    after: Callable[[wism.Gateway], Any],
) -> Any:
    """Connect for real, then hand the session to `after`; it returns what setup gets."""

    async def connect(host: str, port: int, password: str, timeout: float) -> Any:
        return after(await async_connect(host, port, password, timeout))

    return patch("custom_components.wism.async_connect", side_effect=connect)


async def test_setup_and_unload(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    with patch("custom_components.wism.async_connect", wraps=async_connect) as connect:
        entry = await setup_integration()

    assert entry.state is ConfigEntryState.LOADED
    connect.assert_awaited_once_with(HOST, PORT, PASSWORD, 30.0)
    assert entry.runtime_data.language == "en"
    assert fake_gateway.stats()["logons"] == 1
    assert fake_gateway.subscribed()

    assert await hass.config_entries.async_unload(entry.entry_id)
    await hass.async_block_till_done()

    assert entry.state is ConfigEntryState.NOT_LOADED
    await until(hass, closed(fake_gateway))
    assert fake_gateway.stats()["clean_closes"] == 1


async def test_sampling_options_reach_the_gateway(
    fake_gateway: FakeGateway, setup_integration: SetupIntegration
) -> None:
    """Intervals per class and overrides by device and parameter id.

    Overrides of values that are not served are ignored.
    """
    await setup_integration(
        **{
            CONF_FAST_SAMPLING: 10,
            CONF_MEASURED_SAMPLING: 30,
            CONF_SLOW_SAMPLING: 900,
            CONF_SAMPLING_OVERRIDES: {"mk_bm_2_1/360011": "slow", "gone_1/1": "fast"},
        }
    )
    sampling = fake_gateway.sampling()
    assert sampling[BOILER_WATER_TEMPERATURE] == 10
    assert sampling[MIXER_FLOW_TEMPERATURE] == 900
    assert sampling[DHW_SET_POINT] == 900


async def test_sampling_defaults(
    fake_gateway: FakeGateway, setup_integration: SetupIntegration
) -> None:
    await setup_integration()
    sampling = fake_gateway.sampling()
    assert sampling[BOILER_WATER_TEMPERATURE] == 60
    assert sampling[DHW_SET_POINT] == 300


@pytest.mark.parametrize(
    ("language", "expected"),
    [
        ("de", "de"),
        ("de-CH", "de"),
        ("en-GB", "en"),
        ("pt-BR", "pt"),
        ("zh-Hans", "zh"),
        ("xx", "en"),
    ],
)
async def test_language_follows_home_assistant(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    language: str,
    expected: str,
) -> None:
    hass.config.language = language

    entry = await setup_integration()

    assert entry.runtime_data.language == expected
    # the catalog holds the texts of that language only
    assert entry.runtime_data.catalog.language == expected


async def test_configured_language_missing_from_catalog_falls_back(
    hass: HomeAssistant, setup_integration: SetupIntegration
) -> None:
    hass.config.language = "de"

    entry = await setup_integration(language="xx")

    assert entry.runtime_data.language == "de"


async def test_home_assistant_language_option_follows_home_assistant(
    hass: HomeAssistant, setup_integration: SetupIntegration
) -> None:
    hass.config.language = "fr"
    entry = await setup_integration(language=LANGUAGE_HOME_ASSISTANT)
    assert entry.runtime_data.language == "fr"

    # Home Assistant's language changed: the next reload picks it up
    hass.config.language = "de"
    assert await hass.config_entries.async_reload(entry.entry_id)
    await hass.async_block_till_done()
    assert entry.runtime_data.language == "de"
    assert entry.runtime_data.catalog.language == "de"


async def test_configured_language_wins(
    hass: HomeAssistant, setup_integration: SetupIntegration
) -> None:
    hass.config.language = "en"

    entry = await setup_integration(language="fr")

    assert entry.runtime_data.language == "fr"


@pytest.mark.parametrize(
    ("control", "translation_key"),
    [
        (lambda fake: fake.set_unreachable(True), "cannot_connect"),
        (lambda fake: fake.refuse_logon("busy"), "already_connected"),
        (lambda fake: fake.refuse_logon("pending"), "cannot_connect"),
    ],
)
async def test_setup_not_ready_passes_library_backoff(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    config_entry: MockConfigEntry,
    control: Callable[[FakeGateway], None],
    translation_key: str,
) -> None:
    config_entry.add_to_hass(hass)
    control(fake_gateway)

    with pytest.raises(ConfigEntryNotReady) as raised:
        await async_setup_entry(hass, config_entry)  # type: ignore[arg-type]

    # The fake's reconnect delay, as the library reports it.
    assert raised.value.retry_after == pytest.approx(0.05)  # type: ignore[attr-defined]
    assert raised.value.translation_key == translation_key


async def test_setup_retry_state(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)
    fake_gateway.set_unreachable(True)

    await hass.config_entries.async_setup(config_entry.entry_id)

    assert config_entry.state is ConfigEntryState.SETUP_RETRY


async def test_busy_gateway_raises_repair_issue_until_setup_works(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    config_entry: MockConfigEntry,
    issue_registry: ir.IssueRegistry,
) -> None:
    config_entry.add_to_hass(hass)
    fake_gateway.refuse_logon("busy")

    await hass.config_entries.async_setup(config_entry.entry_id)

    issue_id = f"already_connected_{config_entry.entry_id}"
    issue = issue_registry.async_get_issue(DOMAIN, issue_id)
    assert issue is not None
    assert issue.translation_key == "already_connected"
    assert issue.severity is ir.IssueSeverity.WARNING

    fake_gateway.refuse_logon(None)
    await hass.config_entries.async_reload(config_entry.entry_id)
    await hass.async_block_till_done()

    assert config_entry.state is ConfigEntryState.LOADED
    assert issue_registry.async_get_issue(DOMAIN, issue_id) is None


async def test_invalid_credentials_start_reauth(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)
    fake_gateway.set_password("changed")

    await hass.config_entries.async_setup(config_entry.entry_id)
    await hass.async_block_till_done()

    assert config_entry.state is ConfigEntryState.SETUP_ERROR
    flows = hass.config_entries.flow.async_progress_by_handler(DOMAIN)
    assert [flow["context"]["source"] for flow in flows] == [SOURCE_REAUTH]


async def test_catalog_error_fails_setup(
    hass: HomeAssistant, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)
    catalog = MagicMock()
    catalog.default.side_effect = wism.CatalogError("corrupt")

    with patch("custom_components.wism.gateway.Catalog", catalog):
        await hass.config_entries.async_setup(config_entry.entry_id)

    assert config_entry.state is ConfigEntryState.SETUP_ERROR
    assert config_entry.reason is not None
    assert "corrupt" in config_entry.reason


async def test_catalog_loads_once_per_language(hass: HomeAssistant) -> None:
    catalog = MagicMock()
    catalog.default.side_effect = wism.Catalog.default

    with patch("custom_components.wism.gateway.Catalog", catalog):
        first, second = await asyncio.gather(
            async_get_catalog(hass, ["de", "en"]), async_get_catalog(hass, ["de", "en"])
        )
        # the same language preferred differently
        third = await async_get_catalog(hass, ["de-AT", "de", "en"])
        assert catalog.default.call_count == 1
        english = await async_get_catalog(hass, ["en"])

    assert first is second is third
    assert first.language == "de"
    assert english.language == "en"
    assert catalog.default.call_count == 2


async def test_a_catalog_no_entry_uses_is_released(
    hass: HomeAssistant, setup_integration: SetupIntegration
) -> None:
    hass.config.language = "de"
    entry = await setup_integration()
    german = entry.runtime_data.catalog
    assert await async_get_catalog(hass, ["de"]) is german

    hass.config_entries.async_update_entry(entry, options={CONF_LANGUAGE: "en"})
    assert await hass.config_entries.async_reload(entry.entry_id)
    await hass.async_block_till_done()

    assert entry.runtime_data.catalog.language == "en"
    # the German catalog was dropped with the entry that used it
    assert await async_get_catalog(hass, ["de"]) is not german


async def test_other_gateway_at_address_raises_repair_issue(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    config_entry: MockConfigEntry,
    issue_registry: ir.IssueRegistry,
) -> None:
    """Retrying would find the other gateway again: no retry loop, a repair issue."""
    config_entry.add_to_hass(hass)
    fake_gateway.set_identity(serial_number="FAKE00000002", mac_address=None)

    await hass.config_entries.async_setup(config_entry.entry_id)
    await hass.async_block_till_done()

    assert config_entry.state is ConfigEntryState.SETUP_ERROR
    issue_id = f"wrong_gateway_{config_entry.entry_id}"
    issue = issue_registry.async_get_issue(DOMAIN, issue_id)
    assert issue is not None
    assert issue.severity is ir.IssueSeverity.ERROR
    assert issue.translation_placeholders == {"title": "WOLF ISM7", "host": HOST}
    await until(hass, closed(fake_gateway))
    assert fake_gateway.subscribed() == []

    # The configured gateway answers again (e.g. after the user fixed the address).
    fake_gateway.set_identity(serial_number="FAKE00000001", mac_address=None)
    await hass.config_entries.async_reload(config_entry.entry_id)
    await hass.async_block_till_done()

    assert config_entry.state is ConfigEntryState.LOADED
    assert issue_registry.async_get_issue(DOMAIN, issue_id) is None


async def test_detection_failure_closes_session(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)

    def drop(gateway: wism.Gateway) -> wism.Gateway:
        fake_gateway.disconnect()
        return gateway

    with (
        patch_connect(drop),
        spy_close("custom_components.wism") as close,
        pytest.raises(ConfigEntryNotReady) as raised,
    ):
        await async_setup_entry(hass, config_entry)  # type: ignore[arg-type]

    close.assert_awaited_once()
    assert raised.value.translation_key == "cannot_connect"
    assert raised.value.translation_placeholders is not None
    assert "detecting the devices" in raised.value.translation_placeholders["error"]
    await until(hass, closed(fake_gateway))


async def test_stop_closes_session(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    await setup_integration()

    hass.bus.async_fire(EVENT_HOMEASSISTANT_STOP)
    await hass.async_block_till_done()

    await until(hass, closed(fake_gateway))
    assert fake_gateway.stats()["clean_closes"] == 1


async def test_runtime_invalid_credentials_start_reauth(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    entry = await setup_integration()

    gateway = entry.runtime_data.gateway

    with spy_close("custom_components.wism.hub") as close:
        fake_gateway.set_password("changed")
        fake_gateway.disconnect()
        await until(
            hass, lambda: hass.config_entries.flow.async_progress_by_handler(DOMAIN)
        )

    # Closed by the hub, so the reauth flow can log on.
    close.assert_awaited_once_with(gateway)

    flows = hass.config_entries.flow.async_progress_by_handler(DOMAIN)
    assert [flow["context"]["source"] for flow in flows] == [SOURCE_REAUTH]
    assert flows[0]["context"]["entry_id"] == entry.entry_id
    assert state_of(hass, WATER) == STATE_UNAVAILABLE


async def test_runtime_other_gateway_raises_repair_issue_without_reloading(
    hass: HomeAssistant,
    freezer: FrozenDateTimeFactory,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
    issue_registry: ir.IssueRegistry,
) -> None:
    entry = await setup_integration()

    fake_gateway.set_identity(serial_number="FAKE00000002", mac_address=None)
    fake_gateway.disconnect()
    issue_id = f"wrong_gateway_{entry.entry_id}"
    await until(hass, lambda: issue_registry.async_get_issue(DOMAIN, issue_id))

    assert state_of(hass, WATER) == STATE_UNAVAILABLE
    await until(hass, closed(fake_gateway))
    logons = fake_gateway.stats()["logons"]
    freezer.tick(3600)
    async_fire_time_changed(hass)
    await hass.async_block_till_done()
    assert fake_gateway.stats()["logons"] == logons


async def _changes_ending_with(error: BaseException | None) -> AsyncIterator[Any]:
    if error is not None:
        raise error
    return
    yield


@pytest.mark.parametrize(
    ("error", "delay"),
    [
        (None, 60),
        (wism.GatewayUnreachable("lost", 120.0), 120),
        (wism.GatewayUnreachable("lost", 1.0), 60),
        (wism.LogonRefused("refused", 300.0, "busy"), 300),
        (RuntimeError("bug in the library"), 60),
    ],
)
async def test_unexpected_end_of_changes_reloads_after_backoff(
    hass: HomeAssistant,
    freezer: FrozenDateTimeFactory,
    fake_gateway: FakeGateway,
    config_entry: MockConfigEntry,
    error: BaseException | None,
    delay: int,
) -> None:
    """A session the library gave up on is reloaded, but never in a tight loop."""
    config_entry.add_to_hass(hass)
    with patch_connect(
        lambda gateway: SessionProxy(gateway, _changes_ending_with(error))
    ):
        assert await hass.config_entries.async_setup(config_entry.entry_id)
        await hass.async_block_till_done()

    assert config_entry.state is ConfigEntryState.LOADED
    assert state_of(hass, WATER) == STATE_UNAVAILABLE
    freezer.tick(delay - 1)
    async_fire_time_changed(hass)
    await hass.async_block_till_done()
    assert fake_gateway.stats()["logons"] == 1

    freezer.tick(2)
    async_fire_time_changed(hass)
    await hass.async_block_till_done()

    await until(hass, lambda: state_of(hass, WATER) == "45.3")
    assert config_entry.state is ConfigEntryState.LOADED
    assert fake_gateway.stats()["logons"] == 2


async def test_pending_reload_is_cancelled_on_unload(
    hass: HomeAssistant,
    freezer: FrozenDateTimeFactory,
    fake_gateway: FakeGateway,
    config_entry: MockConfigEntry,
) -> None:
    config_entry.add_to_hass(hass)
    with patch_connect(
        lambda gateway: SessionProxy(gateway, _changes_ending_with(None))
    ):
        assert await hass.config_entries.async_setup(config_entry.entry_id)
        await hass.async_block_till_done()

    assert await hass.config_entries.async_unload(config_entry.entry_id)
    freezer.tick(3600)
    async_fire_time_changed(hass)
    await hass.async_block_till_done()

    assert config_entry.state is ConfigEntryState.NOT_LOADED
    assert fake_gateway.stats()["logons"] == 1


async def test_devices_and_hub(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    device_registry: dr.DeviceRegistry,
) -> None:
    entry = await setup_integration()

    def device(slug: str | None) -> dr.DeviceEntry:
        identifier = IDENTITY if slug is None else f"{IDENTITY}_{slug}"
        found = device_registry.async_get_device_by_identifier(
            (DOMAIN, identifier), entry.entry_id
        )
        assert found is not None, slug
        return found

    hub = device(None)
    assert hub.manufacturer == "WOLF"
    assert hub.model == "ISM7"
    assert hub.sw_version == "4.50"
    assert hub.config_entry_id == entry.entry_id

    boiler = device("cgb_2_1")
    assert boiler.name == "Heating appliance"
    assert boiler.model == "CGB-2"
    assert boiler.via_device_id == hub.id

    control = device("bm_2_0")
    assert control.sw_version == "330"
    assert control.via_device_id == hub.id
    # As the library nests them: the mixer circuit under its mixer module, hot water
    # under the heat generator.
    assert device("mk_bm_2_1").via_device_id == device("mm_1").id
    assert device("mm_1").via_device_id == hub.id
    assert device("wwsystem_bm_2_0").via_device_id == boiler.id


async def test_read_only_switch_replaces_entities(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    entity_registry: er.EntityRegistry,
) -> None:
    """Toggling read-only moves writable parameters between platforms, no leftovers."""
    entry = await setup_integration()
    unique_id = f"{IDENTITY}_wwsystem_bm_2_0_350009"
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
    unique_id = f"{IDENTITY}_cgb_2_1_180054"
    assert entity_registry.async_get_entity_id("sensor", DOMAIN, unique_id)

    hass.config_entries.async_update_entry(entry, options={"expert": False})
    await hass.config_entries.async_reload(entry.entry_id)
    await hass.async_block_till_done()

    assert entity_registry.async_get_entity_id("sensor", DOMAIN, unique_id) is None


async def test_undetected_device_keeps_its_entities(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    entity_registry: er.EntityRegistry,
) -> None:
    """A device missing from one detection is not wiped with its customizations."""
    entry = await setup_integration()
    unique_id = f"{IDENTITY}_mk_bm_2_1_360011"
    assert entity_registry.async_get_entity_id("sensor", DOMAIN, unique_id)

    # The same gateway, but the mixer module (0x51) does not answer this time.
    without_mixer = FakeGateway(password=PASSWORD, host=HOST, port=PORT)
    without_mixer.add_bus_device(
        bus_address=0x08,
        device_id=0x21,
        software_version=0x70,
        software_revision=0x01,
        config=0x405A,
    )
    without_mixer.add_bus_device(
        bus_address=0x35,
        device_id=0x20,
        software_version=0x02,
        software_revision=0x04,
        config=0xC000,
    )
    await hass.config_entries.async_reload(entry.entry_id)
    await hass.async_block_till_done()

    assert entry.state is ConfigEntryState.LOADED
    assert "mk_bm_2_1" not in {d.slug for d in entry.runtime_data.installation.devices}
    assert entity_registry.async_get_entity_id("sensor", DOMAIN, unique_id)
    without_mixer.close()


async def test_only_undetected_devices_can_be_removed(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    device_registry: dr.DeviceRegistry,
) -> None:
    entry = await setup_integration()
    boiler = device_registry.async_get_device_by_identifier(
        (DOMAIN, f"{IDENTITY}_cgb_2_1"), entry.entry_id
    )
    hub = device_registry.async_get_device_by_identifier(
        (DOMAIN, IDENTITY), entry.entry_id
    )
    gone = device_registry.async_get_or_create(
        config_entry_id=entry.entry_id, identifiers={(DOMAIN, f"{IDENTITY}_mm_9")}
    )
    assert boiler is not None
    assert hub is not None

    assert not await async_remove_config_entry_device(hass, entry, boiler)
    assert not await async_remove_config_entry_device(hass, entry, hub)
    assert await async_remove_config_entry_device(hass, entry, gone)

    # Not loaded: WOLF devices can go, the gateway itself cannot.
    assert await hass.config_entries.async_unload(entry.entry_id)
    assert await async_remove_config_entry_device(hass, entry, boiler)
    assert not await async_remove_config_entry_device(hass, entry, hub)


async def test_hub_close_failure_is_logged(
    hass: HomeAssistant,
    setup_integration: SetupIntegration,
    caplog: pytest.LogCaptureFixture,
) -> None:
    entry = await setup_integration()
    gateway = entry.runtime_data.gateway
    entry.runtime_data.gateway = SessionProxy(gateway, _changes_ending_with(None))  # type: ignore[assignment]
    with patch.object(
        SessionProxy,
        "close",
        AsyncMock(side_effect=wism.GatewayError("broken")),
        create=True,
    ):
        assert await hass.config_entries.async_unload(entry.entry_id)

    assert "Closing the gateway session failed: broken" in caplog.text
    await gateway.close()


async def _identity_of(fake: FakeGateway) -> str:
    gateway = await wism.Gateway.connect(fake.host, PASSWORD, port=fake.port)
    identity = gateway.info.identity
    await gateway.close()
    return identity


async def test_firmware_adding_a_serial_number_keeps_the_entry(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    entity_registry: er.EntityRegistry,
    issue_registry: ir.IssueRegistry,
) -> None:
    """The gateway was set up by its MAC address; its new serial number is accepted."""
    fake_gateway.set_identity(serial_number=None, mac_address="02:00:00:00:00:01")
    by_mac = await _identity_of(fake_gateway)
    entry = MockConfigEntry(
        domain=DOMAIN, title="WOLF ISM7", unique_id=by_mac, data=dict(ENTRY_DATA)
    )
    entry.add_to_hass(hass)
    assert await hass.config_entries.async_setup(entry.entry_id)
    await until(hass, lambda: entry.runtime_data.hub.online)
    water = entity_registry.async_get(WATER)
    assert water is not None
    assert water.unique_id.startswith(by_mac)
    assert await hass.config_entries.async_unload(entry.entry_id)

    fake_gateway.set_identity(
        serial_number="FAKE00000001", mac_address="02:00:00:00:00:01"
    )
    assert await hass.config_entries.async_setup(entry.entry_id)
    await until(hass, lambda: entry.runtime_data.hub.online)

    assert entry.state is ConfigEntryState.LOADED
    assert (
        issue_registry.async_get_issue(DOMAIN, f"wrong_gateway_{entry.entry_id}")
        is None
    )
    # Never renamed: the entry and its entities keep their unique ids.
    assert entry.unique_id == by_mac
    assert entity_registry.async_get(WATER) == water
    assert set(entry.data[CONF_IDENTITIES]) == {by_mac, IDENTITY}


async def test_stored_identities_are_accepted(
    hass: HomeAssistant, fake_gateway: FakeGateway
) -> None:
    """Once the serial number's id is stored, a gateway that no longer reads its MAC
    address (best effort) is still the same."""
    entry = MockConfigEntry(
        domain=DOMAIN,
        title="WOLF ISM7",
        unique_id="000000000000000000000000",
        data={**ENTRY_DATA, CONF_IDENTITIES: [IDENTITY]},
    )
    entry.add_to_hass(hass)
    fake_gateway.set_identity(serial_number="FAKE00000001", mac_address=None)

    assert await hass.config_entries.async_setup(entry.entry_id)
    await hass.async_block_till_done()

    assert entry.state is ConfigEntryState.LOADED
    assert entry.unique_id == "000000000000000000000000"


async def test_a_module_missing_after_a_reconnect_reloads_the_entry(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
    entity_registry: er.EntityRegistry,
) -> None:
    fake_gateway.set_value(*MIXER_FLOW_TEMPERATURE, 382)
    entry = await setup_integration()
    assert state_of(hass, MIXER) == "38.2"
    first = entry.runtime_data.gateway

    fake_gateway.remove_bus_device(0x51)
    fake_gateway.disconnect()

    await until(
        hass,
        lambda: (
            entry.state is ConfigEntryState.LOADED
            and entry.runtime_data.gateway is not first
            and entry.runtime_data.hub.online
        ),
    )
    assert "mk_bm_2_1" not in {d.slug for d in entry.runtime_data.installation.devices}
    # Not the last value of a module that does not answer.
    assert state_of(hass, MIXER) == STATE_UNAVAILABLE
    # Kept, in case the module answers again.
    assert entity_registry.async_get(MIXER) is not None


async def test_a_new_module_after_a_reconnect_reloads_the_entry(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
) -> None:
    fake_gateway.remove_bus_device(0x51)
    entry = await setup_integration()
    assert hass.states.get(MIXER) is None

    fake_gateway.add_bus_device(
        bus_address=0x51,
        device_id=0x14,
        software_version=0x02,
        software_revision=0x08,
        config=0x10,
    )
    fake_gateway.disconnect()

    await until(hass, lambda: hass.states.get(MIXER) is not None)
    await until(hass, lambda: entry.runtime_data.hub.online)
    assert entry.state is ConfigEntryState.LOADED


async def test_removing_the_entry_deletes_its_repair_issues(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    config_entry: MockConfigEntry,
    issue_registry: ir.IssueRegistry,
) -> None:
    config_entry.add_to_hass(hass)
    fake_gateway.refuse_logon("busy")
    await hass.config_entries.async_setup(config_entry.entry_id)
    async_create_wrong_gateway_issue(hass, config_entry)
    assert issue_registry.async_get_issue(
        DOMAIN, f"already_connected_{config_entry.entry_id}"
    )

    await hass.config_entries.async_remove(config_entry.entry_id)
    await hass.async_block_till_done()

    assert not [i for i in issue_registry.issues.values() if i.domain == DOMAIN]


async def test_a_failing_entity_update_does_not_stop_the_changes(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    setup_integration: SetupIntegration,
    caplog: pytest.LogCaptureFixture,
) -> None:
    entry = await setup_integration()

    def broken() -> None:
        raise ValueError("broken entity")

    entry.runtime_data.hub.async_add_listener("cgb_2_1", "180005", broken)
    fake_gateway.set_value(*BOILER_WATER_TEMPERATURE, 470)
    await until(hass, lambda: state_of(hass, WATER) == "47")
    assert "broken entity" in caplog.text

    # Still consuming.
    fake_gateway.set_value(*BOILER_WATER_TEMPERATURE, 480)
    await until(hass, lambda: state_of(hass, WATER) == "48")
