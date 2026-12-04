"""Config flow: user step, reauth, reconfigure and options."""

from __future__ import annotations

import asyncio
from collections.abc import Callable
from typing import Any
from unittest.mock import MagicMock, patch

from homeassistant import config_entries
from homeassistant.config_entries import ConfigEntryState
from homeassistant.const import CONF_HOST, CONF_PASSWORD, CONF_PORT
from homeassistant.core import HomeAssistant
from homeassistant.data_entry_flow import FlowResultType
from homeassistant.helpers import entity_registry as er
import pytest
from pytest_homeassistant_custom_component.common import MockConfigEntry
import wism
from wism.testing import FakeGateway

from custom_components.wism.config_flow import _async_resolve
from custom_components.wism.const import (
    CONF_EXPERT,
    CONF_FAST_SAMPLING,
    CONF_IDENTITIES,
    CONF_LANGUAGE,
    CONF_MEASURED_SAMPLING,
    CONF_READ_ONLY,
    CONF_SAMPLING_OVERRIDES,
    CONF_SLOW_SAMPLING,
    DOMAIN,
    LANGUAGE_HOME_ASSISTANT,
)
from custom_components.wism.helpers import async_close_quietly

from .conftest import (
    ENTRY_DATA,
    HOST,
    IDENTITY,
    PASSWORD,
    PORT,
    SetupIntegration,
    until,
)

USER_INPUT = {CONF_HOST: HOST, CONF_PORT: PORT, CONF_PASSWORD: PASSWORD}
OTHER_HOST = "wism-test-2.invalid"


def closed(fake: FakeGateway) -> Callable[[], bool]:
    return lambda: fake.stats()["open"] == 0


def spy_close(module: str) -> Any:
    """Records the integration's own closes; the library would also close a dropped session."""
    return patch(f"{module}.async_close_quietly", wraps=async_close_quietly)


def without_identities(data: Any) -> dict[str, Any]:
    return {k: v for k, v in data.items() if k != CONF_IDENTITIES}


async def _start_user_flow(hass: HomeAssistant) -> str:
    result = await hass.config_entries.flow.async_init(
        DOMAIN, context={"source": config_entries.SOURCE_USER}
    )
    assert result["type"] is FlowResultType.FORM
    assert result["step_id"] == "user"
    assert result["errors"] == {}
    return result["flow_id"]


async def test_user_flow_creates_entry(
    hass: HomeAssistant, fake_gateway: FakeGateway
) -> None:
    flow_id = await _start_user_flow(hass)

    with (
        patch("custom_components.wism.async_setup_entry", return_value=True),
        spy_close("custom_components.wism.config_flow") as close,
    ):
        result = await hass.config_entries.flow.async_configure(flow_id, USER_INPUT)

    assert result["type"] is FlowResultType.CREATE_ENTRY
    assert result["title"] == "WOLF ISM7"
    assert without_identities(result["data"]) == ENTRY_DATA
    assert IDENTITY in result["data"][CONF_IDENTITIES]
    assert result["result"].unique_id == IDENTITY
    # The gateway accepts one client: the flow hands the session back.
    close.assert_awaited_once()
    await until(hass, closed(fake_gateway))


@pytest.mark.parametrize(
    ("control", "expected"),
    [
        (lambda fake: fake.set_unreachable(True), "cannot_connect"),
        (lambda fake: fake.set_password("other"), "invalid_auth"),
        (lambda fake: fake.refuse_logon("busy"), "already_connected"),
        (lambda fake: fake.refuse_logon("pending"), "cannot_connect"),
    ],
)
async def test_user_flow_errors_then_recovers(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    control: Callable[[FakeGateway], None],
    expected: str,
) -> None:
    flow_id = await _start_user_flow(hass)
    control(fake_gateway)

    result = await hass.config_entries.flow.async_configure(flow_id, USER_INPUT)

    assert result["type"] is FlowResultType.FORM
    assert result["errors"] == {"base": expected}

    fake_gateway.set_unreachable(False)
    fake_gateway.set_password(PASSWORD)
    fake_gateway.refuse_logon(None)
    with patch("custom_components.wism.async_setup_entry", return_value=True):
        result = await hass.config_entries.flow.async_configure(flow_id, USER_INPUT)
    assert result["type"] is FlowResultType.CREATE_ENTRY


@pytest.mark.parametrize(
    ("error", "expected"),
    [
        (wism.TlsError("handshake failed"), "tls_error"),
        (
            wism.TlsError("gateway certificate not trusted: hostname mismatch"),
            "tls_error",
        ),
        (RuntimeError("bug"), "unknown"),
    ],
)
async def test_user_flow_errors_the_fake_cannot_produce(
    hass: HomeAssistant, error: BaseException, expected: str
) -> None:
    """The fake speaks no TLS, and the library has no bugs to raise on demand."""
    flow_id = await _start_user_flow(hass)

    with patch("custom_components.wism.config_flow.async_connect", side_effect=error):
        result = await hass.config_entries.flow.async_configure(flow_id, USER_INPUT)

    assert result["type"] is FlowResultType.FORM
    assert result["errors"] == {"base": expected}


async def test_user_flow_aborts_for_configured_gateway_and_updates_address(
    hass: HomeAssistant, fake_gateway: FakeGateway
) -> None:
    """Same gateway under a new address: abort and remember the new address."""
    entry = MockConfigEntry(
        domain=DOMAIN,
        unique_id=IDENTITY,
        data={**ENTRY_DATA, CONF_HOST: OTHER_HOST},
    )
    entry.add_to_hass(hass)
    flow_id = await _start_user_flow(hass)

    with patch("custom_components.wism.async_setup_entry", return_value=True):
        result = await hass.config_entries.flow.async_configure(flow_id, USER_INPUT)

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "already_configured"
    assert entry.data[CONF_HOST] == HOST
    await until(hass, closed(fake_gateway))


async def test_user_flow_aborts_for_configured_address_without_connecting(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    """A configured gateway is busy with its entry: do not try a second client."""
    config_entry.add_to_hass(hass)
    flow_id = await _start_user_flow(hass)

    result = await hass.config_entries.flow.async_configure(flow_id, USER_INPUT)

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "already_configured"
    assert fake_gateway.stats()["connections"] == 0


async def test_user_flow_same_host_other_port_is_another_gateway(
    hass: HomeAssistant, fake_gateway: FakeGateway
) -> None:
    """Port forwarding: one host, several gateways."""
    MockConfigEntry(
        domain=DOMAIN,
        unique_id="000000000000000000000000",
        data={**ENTRY_DATA, CONF_PORT: 9093},
    ).add_to_hass(hass)
    flow_id = await _start_user_flow(hass)

    with patch("custom_components.wism.async_setup_entry", return_value=True):
        result = await hass.config_entries.flow.async_configure(flow_id, USER_INPUT)

    assert result["type"] is FlowResultType.CREATE_ENTRY


async def test_reauth_updates_password(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)
    fake_gateway.set_password("new-secret")
    result = await config_entry.start_reauth_flow(hass)
    assert result["type"] is FlowResultType.FORM
    assert result["step_id"] == "reauth_confirm"

    result = await hass.config_entries.flow.async_configure(
        result["flow_id"], {CONF_PASSWORD: "still-wrong"}
    )
    assert result["type"] is FlowResultType.FORM
    assert result["errors"] == {"base": "invalid_auth"}

    result = await hass.config_entries.flow.async_configure(
        result["flow_id"], {CONF_PASSWORD: "new-secret"}
    )
    await hass.async_block_till_done()

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "reauth_successful"
    assert config_entry.data[CONF_PASSWORD] == "new-secret"
    assert config_entry.state is ConfigEntryState.LOADED


async def test_reauth_rejects_other_gateway(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)
    result = await config_entry.start_reauth_flow(hass)
    fake_gateway.set_identity(serial_number="FAKE00000002", mac_address=None)

    result = await hass.config_entries.flow.async_configure(
        result["flow_id"], {CONF_PASSWORD: PASSWORD}
    )

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "wrong_gateway"
    assert config_entry.data[CONF_PASSWORD] == PASSWORD
    await until(hass, closed(fake_gateway))


async def _start_reconfigure(
    hass: HomeAssistant, entry: MockConfigEntry
) -> dict[str, Any]:
    result = await entry.start_reconfigure_flow(hass)
    assert result["type"] is FlowResultType.FORM
    assert result["step_id"] == "reconfigure"
    return dict(result)


async def _loaded(hass: HomeAssistant, entry: MockConfigEntry) -> None:
    entry.add_to_hass(hass)
    assert await hass.config_entries.async_setup(entry.entry_id)
    await hass.async_block_till_done()
    assert entry.state is ConfigEntryState.LOADED


async def test_reconfigure_changes_address_of_loaded_entry(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    """The entry holds the gateway's only session: the flow hands it over and back."""
    moved = FakeGateway.reference(password=PASSWORD, host=OTHER_HOST)
    await _loaded(hass, config_entry)
    result = await _start_reconfigure(hass, config_entry)

    with spy_close("custom_components.wism") as close:
        result = await hass.config_entries.flow.async_configure(
            result["flow_id"], {CONF_HOST: OTHER_HOST, CONF_PORT: PORT}
        )
        await hass.async_block_till_done()

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "reconfigure_successful"
    # The password field was left empty: the stored one stays.
    assert without_identities(config_entry.data) == {
        **ENTRY_DATA,
        CONF_HOST: OTHER_HOST,
    }
    assert config_entry.state is ConfigEntryState.LOADED
    close.assert_awaited_once()
    assert moved.stats()["open"] == 1
    moved.close()


@pytest.mark.parametrize(
    ("serial_number", "error"),
    [("FAKE00000002", "wrong_gateway"), ("FAKE00000001", "cannot_connect")],
)
async def test_reconfigure_errors_keep_the_entry(
    hass: HomeAssistant,
    fake_gateway: FakeGateway,
    config_entry: MockConfigEntry,
    serial_number: str,
    error: str,
) -> None:
    other = FakeGateway.reference(
        password=PASSWORD,
        host=OTHER_HOST,
        serial_number=serial_number,
        mac_address="02:00:00:00:00:02",
    )
    if error == "cannot_connect":
        other.set_unreachable(True)
    await _loaded(hass, config_entry)
    data = dict(config_entry.data)
    result = await _start_reconfigure(hass, config_entry)

    with spy_close("custom_components.wism") as close:
        result = await hass.config_entries.flow.async_configure(
            result["flow_id"], {CONF_HOST: OTHER_HOST, CONF_PORT: PORT}
        )
        await hass.async_block_till_done()

    assert result["type"] is FlowResultType.FORM
    assert result["errors"] == {"base": error}
    assert config_entry.data == data
    # The entry handed its session over while the address was checked; it stays unloaded
    # while the user may try another address.
    close.assert_awaited_once()
    assert config_entry.state is ConfigEntryState.NOT_LOADED

    # The user gives up: back on the old address.
    hass.config_entries.flow.async_abort(result["flow_id"])
    await until(hass, lambda: config_entry.state is ConfigEntryState.LOADED)
    other.close()


async def test_reconfigure_retry_after_an_error(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    """A second try finds the gateway free: no reload of the entry in between."""
    moved = FakeGateway.reference(password=PASSWORD, host=OTHER_HOST)
    await _loaded(hass, config_entry)
    result = await _start_reconfigure(hass, config_entry)
    result = await hass.config_entries.flow.async_configure(
        result["flow_id"], {CONF_HOST: "wism-test-3.invalid", CONF_PORT: PORT}
    )
    await hass.async_block_till_done()
    assert result["errors"] == {"base": "cannot_connect"}
    assert config_entry.state is ConfigEntryState.NOT_LOADED

    result = await hass.config_entries.flow.async_configure(
        result["flow_id"], {CONF_HOST: OTHER_HOST, CONF_PORT: PORT}
    )
    await hass.async_block_till_done()

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "reconfigure_successful"
    assert config_entry.data[CONF_HOST] == OTHER_HOST
    assert config_entry.state is ConfigEntryState.LOADED
    assert fake_gateway.stats()["logons"] == 1
    moved.close()


async def test_reconfigure_unloads_an_entry_that_waits_to_retry(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    fake_gateway.set_unreachable(True)
    config_entry.add_to_hass(hass)
    await hass.config_entries.async_setup(config_entry.entry_id)
    assert config_entry.state is ConfigEntryState.SETUP_RETRY
    fake_gateway.set_unreachable(False)
    result = await _start_reconfigure(hass, config_entry)
    states: list[ConfigEntryState] = []

    async def validate(*args: Any) -> Any:
        # No retry may take the gateway while the flow checks it.
        states.append(config_entry.state)
        return await validate_for_real(*args)

    from custom_components.wism import config_flow

    validate_for_real = config_flow._async_validate
    with patch.object(config_flow, "_async_validate", validate):
        result = await hass.config_entries.flow.async_configure(
            result["flow_id"], {CONF_HOST: HOST, CONF_PORT: PORT}
        )
        await hass.async_block_till_done()

    assert states == [ConfigEntryState.NOT_LOADED]
    assert result["reason"] == "reconfigure_successful"
    assert config_entry.state is ConfigEntryState.LOADED


async def test_reconfigure_cancelled_reloads_the_entry(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    """Home Assistant cancels the step when the browser goes away mid-check."""
    await _loaded(hass, config_entry)
    result = await _start_reconfigure(hass, config_entry)
    checking = asyncio.Event()

    async def hang(*args: Any) -> Any:
        checking.set()
        await asyncio.Event().wait()

    with patch("custom_components.wism.config_flow._async_validate", hang):
        step = asyncio.ensure_future(
            hass.config_entries.flow.async_configure(
                result["flow_id"], {CONF_HOST: OTHER_HOST, CONF_PORT: PORT}
            )
        )
        await checking.wait()
        assert config_entry.state is ConfigEntryState.NOT_LOADED
        step.cancel()
        with pytest.raises(asyncio.CancelledError):
            await step

    await until(hass, lambda: config_entry.state is ConfigEntryState.LOADED)


async def test_reconfigure_fixes_a_wrong_password(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    fake_gateway.set_password("new-secret")
    config_entry.add_to_hass(hass)
    await hass.config_entries.async_setup(config_entry.entry_id)
    assert config_entry.state is ConfigEntryState.SETUP_ERROR
    result = await _start_reconfigure(hass, config_entry)

    result = await hass.config_entries.flow.async_configure(
        result["flow_id"], {CONF_HOST: HOST, CONF_PORT: PORT}
    )
    assert result["errors"] == {"base": "invalid_auth"}

    result = await hass.config_entries.flow.async_configure(
        result["flow_id"],
        {CONF_HOST: HOST, CONF_PORT: PORT, CONF_PASSWORD: "new-secret"},
    )
    await hass.async_block_till_done()

    assert result["reason"] == "reconfigure_successful"
    assert config_entry.data[CONF_PASSWORD] == "new-secret"
    assert config_entry.state is ConfigEntryState.LOADED


async def test_reconfigure_accepts_any_stored_identity(
    hass: HomeAssistant, fake_gateway: FakeGateway
) -> None:
    entry = MockConfigEntry(
        domain=DOMAIN,
        unique_id="000000000000000000000000",
        data={**ENTRY_DATA, CONF_HOST: OTHER_HOST, CONF_IDENTITIES: [IDENTITY]},
    )
    entry.add_to_hass(hass)
    result = await _start_reconfigure(hass, entry)

    result = await hass.config_entries.flow.async_configure(
        result["flow_id"], {CONF_HOST: HOST, CONF_PORT: PORT}
    )
    await hass.async_block_till_done()

    assert result["reason"] == "reconfigure_successful"
    assert entry.unique_id == "000000000000000000000000"


async def test_user_flow_aborts_for_gateway_known_by_another_identity(
    hass: HomeAssistant, fake_gateway: FakeGateway
) -> None:
    """Set up by its MAC address; a firmware update added a serial number since."""
    entry = MockConfigEntry(
        domain=DOMAIN,
        unique_id="000000000000000000000000",
        data={**ENTRY_DATA, CONF_HOST: OTHER_HOST, CONF_IDENTITIES: [IDENTITY]},
    )
    entry.add_to_hass(hass)
    flow_id = await _start_user_flow(hass)

    with patch("custom_components.wism.async_setup_entry", return_value=True):
        result = await hass.config_entries.flow.async_configure(flow_id, USER_INPUT)

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "already_configured"
    assert entry.data[CONF_HOST] == HOST
    assert len(hass.config_entries.async_entries(DOMAIN)) == 1


async def test_user_flow_aborts_for_another_name_of_a_configured_address(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    """The library's lease is per resolved address: probing would wait for the entry."""
    config_entry.add_to_hass(hass)
    flow_id = await _start_user_flow(hass)

    async def resolve(host: str) -> set[str]:
        return {"192.0.2.10"}

    with patch("custom_components.wism.config_flow._async_resolve", resolve):
        result = await hass.config_entries.flow.async_configure(
            flow_id, {**USER_INPUT, CONF_HOST: "alias.invalid"}
        )

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "already_configured"
    assert fake_gateway.stats()["connections"] == 0


async def test_reconfigure_rejects_address_of_another_entry(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)
    MockConfigEntry(
        domain=DOMAIN,
        unique_id="000000000000000000000000",
        data={**ENTRY_DATA, CONF_HOST: OTHER_HOST},
    ).add_to_hass(hass)
    result = await _start_reconfigure(hass, config_entry)

    result = await hass.config_entries.flow.async_configure(
        result["flow_id"], {CONF_HOST: OTHER_HOST, CONF_PORT: PORT}
    )

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "already_configured"
    assert fake_gateway.stats()["connections"] == 0


async def test_options_flow(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    hass.config.language = "de"
    config_entry.add_to_hass(hass)
    assert await hass.config_entries.async_setup(config_entry.entry_id)
    await hass.async_block_till_done()

    result = await hass.config_entries.options.async_init(config_entry.entry_id)
    assert result["type"] is FlowResultType.FORM
    assert result["step_id"] == "init"
    schema = result["data_schema"].schema
    defaults = {str(key): key.default() for key in schema}
    assert defaults == {
        CONF_LANGUAGE: LANGUAGE_HOME_ASSISTANT,
        CONF_EXPERT: False,
        CONF_READ_ONLY: False,
        CONF_FAST_SAMPLING: 60,
        CONF_MEASURED_SAMPLING: 60,
        CONF_SLOW_SAMPLING: 300,
    }
    fast = (
        result["data_schema"]
        .schema[next(key for key in schema if str(key) == CONF_FAST_SAMPLING)]
        .config
    )
    assert fast["min"] == 10

    result = await hass.config_entries.options.async_configure(
        result["flow_id"],
        {
            CONF_LANGUAGE: "en",
            CONF_EXPERT: True,
            CONF_READ_ONLY: True,
            CONF_FAST_SAMPLING: 10,
            CONF_MEASURED_SAMPLING: 30,
            CONF_SLOW_SAMPLING: 300,
        },
    )
    assert result["type"] is FlowResultType.FORM
    assert result["step_id"] == "sampling_overrides"
    result = await hass.config_entries.options.async_configure(result["flow_id"], {})
    await hass.async_block_till_done()

    assert result["type"] is FlowResultType.CREATE_ENTRY
    assert config_entry.options == {
        CONF_LANGUAGE: "en",
        CONF_EXPERT: True,
        CONF_READ_ONLY: True,
        CONF_FAST_SAMPLING: 10,
        CONF_MEASURED_SAMPLING: 30,
        CONF_SLOW_SAMPLING: 300,
        CONF_SAMPLING_OVERRIDES: {},
    }
    # Reloaded with the new options: a new session, detected in English, read-only.
    assert config_entry.state is ConfigEntryState.LOADED
    assert config_entry.runtime_data.language == "en"
    assert config_entry.runtime_data.read_only
    assert fake_gateway.stats()["logons"] == 2


async def test_options_flow_offers_home_assistant_language_and_catalog_languages(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    hass.config.language = "fr"
    config_entry.add_to_hass(hass)
    hass.config_entries.async_update_entry(config_entry, options={CONF_LANGUAGE: "en"})
    assert await hass.config_entries.async_setup(config_entry.entry_id)
    await hass.async_block_till_done()

    result = await hass.config_entries.options.async_init(config_entry.entry_id)
    language = next(
        key for key in result["data_schema"].schema if str(key) == CONF_LANGUAGE
    )
    # an explicit language stays the default
    assert language.default() == "en"
    selector = result["data_schema"].schema[language].config
    assert selector["options"][0] == LANGUAGE_HOME_ASSISTANT
    assert {"de", "en", "fr"} <= set(selector["options"])
    assert selector["translation_key"] == CONF_LANGUAGE

    result = await hass.config_entries.options.async_configure(
        result["flow_id"],
        {
            CONF_LANGUAGE: LANGUAGE_HOME_ASSISTANT,
            CONF_EXPERT: False,
            CONF_READ_ONLY: False,
            CONF_FAST_SAMPLING: 60,
            CONF_MEASURED_SAMPLING: 60,
            CONF_SLOW_SAMPLING: 300,
        },
    )
    result = await hass.config_entries.options.async_configure(result["flow_id"], {})
    await hass.async_block_till_done()

    assert result["type"] is FlowResultType.CREATE_ENTRY
    assert config_entry.runtime_data.language == "fr"


def _entity_id(
    hass: HomeAssistant, config_entry: MockConfigEntry, slug: str, key: str
) -> str:
    registry = er.async_get(hass)
    unique_id = f"{IDENTITY}_{slug}_{key}"
    entity_id = next(
        e.entity_id
        for e in er.async_entries_for_config_entry(registry, config_entry.entry_id)
        if e.unique_id == unique_id
    )
    return entity_id


async def _sampling_overrides_step(
    hass: HomeAssistant, config_entry: MockConfigEntry
) -> str:
    result = await hass.config_entries.options.async_init(config_entry.entry_id)
    result = await hass.config_entries.options.async_configure(
        result["flow_id"],
        {
            CONF_LANGUAGE: LANGUAGE_HOME_ASSISTANT,
            CONF_EXPERT: True,
            CONF_READ_ONLY: False,
            CONF_FAST_SAMPLING: 10,
            CONF_MEASURED_SAMPLING: 30,
            CONF_SLOW_SAMPLING: 300,
        },
    )
    assert result["step_id"] == "sampling_overrides"
    return str(result["flow_id"])


async def test_options_flow_sampling_overrides(
    hass: HomeAssistant, setup_integration: SetupIntegration
) -> None:
    """Overrides are chosen per entity and stored by device and parameter id."""
    config_entry = await setup_integration(**{CONF_EXPERT: True})
    temperature = _entity_id(hass, config_entry, "cgb_2_1", "180005")
    pressure = _entity_id(hass, config_entry, "cgb_2_1", "180051")
    room = _entity_id(hass, config_entry, "mk_bm_2_1", "360116")

    flow_id = await _sampling_overrides_step(hass, config_entry)
    # an entity in two classes is refused
    result = await hass.config_entries.options.async_configure(
        flow_id, {"fast": [room], "slow": [room]}
    )
    assert result["type"] is FlowResultType.FORM
    assert result["errors"] == {"base": "sampling_overlap"}

    result = await hass.config_entries.options.async_configure(
        flow_id, {"fast": [room], "measured": [pressure], "slow": [temperature]}
    )
    await hass.async_block_till_done()
    assert result["type"] is FlowResultType.CREATE_ENTRY
    assert config_entry.options[CONF_SAMPLING_OVERRIDES] == {
        "mk_bm_2_1/360116": "fast",
        "cgb_2_1/180051": "measured",
        "cgb_2_1/180005": "slow",
    }

    # shown again as chosen
    flow_id = await _sampling_overrides_step(hass, config_entry)
    result = await hass.config_entries.options.async_configure(flow_id, None)
    assert result["step_id"] == "sampling_overrides"
    suggested = {
        str(key): key.description["suggested_value"]
        for key in result["data_schema"].schema
        if key.description
    }
    assert suggested == {"fast": [room], "measured": [pressure], "slow": [temperature]}
    await hass.config_entries.options.async_configure(flow_id, {})


async def test_options_flow_aborts_without_catalog(
    hass: HomeAssistant, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)
    catalog = MagicMock()
    catalog.default.side_effect = wism.CatalogError("corrupt")

    with patch("custom_components.wism.gateway.Catalog", catalog):
        result = await hass.config_entries.options.async_init(config_entry.entry_id)

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "catalog_error"


@pytest.mark.parametrize(
    ("host", "addresses"),
    [
        ("192.0.2.10", {"192.0.2.10"}),
        ("2001:db8::0:1", {"2001:db8::1"}),
        ("gateway.invalid", {"gateway.invalid"}),
    ],
)
async def test_resolve_without_dns(host: str, addresses: set[str]) -> None:
    assert await _async_resolve(host) == addresses
