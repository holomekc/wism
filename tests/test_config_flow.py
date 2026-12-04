"""Config flow: user step, reauth, reconfigure and options."""

from __future__ import annotations

from collections.abc import Callable
from typing import Any
from unittest.mock import MagicMock, patch

from homeassistant import config_entries
from homeassistant.config_entries import ConfigEntryState
from homeassistant.const import CONF_HOST, CONF_PASSWORD, CONF_PORT
from homeassistant.core import HomeAssistant
from homeassistant.data_entry_flow import FlowResultType
import pytest
from pytest_homeassistant_custom_component.common import MockConfigEntry
import wism
from wism.testing import FakeGateway

from custom_components.wism.const import (
    CONF_EXPERT,
    CONF_LANGUAGE,
    CONF_POLL_INTERVAL,
    CONF_READ_ONLY,
    DOMAIN,
)

from .conftest import ENTRY_DATA, HOST, IDENTITY, PASSWORD, PORT, until

USER_INPUT = {CONF_HOST: HOST, CONF_PORT: PORT, CONF_PASSWORD: PASSWORD}
OTHER_HOST = "wism-test-2.invalid"


def closed(fake: FakeGateway) -> Callable[[], bool]:
    return lambda: fake.stats()["open"] == 0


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

    with patch("custom_components.wism.async_setup_entry", return_value=True):
        result = await hass.config_entries.flow.async_configure(flow_id, USER_INPUT)

    assert result["type"] is FlowResultType.CREATE_ENTRY
    assert result["title"] == "WOLF ISM7"
    assert result["data"] == ENTRY_DATA
    assert result["result"].unique_id == IDENTITY
    # The gateway accepts one client: the flow hands the session back.
    await until(hass, closed(fake_gateway))
    assert fake_gateway.stats()["clean_closes"] == 1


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


async def test_reconfigure_changes_address_of_loaded_entry(
    hass: HomeAssistant, fake_gateway: FakeGateway, config_entry: MockConfigEntry
) -> None:
    """The entry holds the gateway's only session: the flow hands it over and back."""
    moved = FakeGateway.reference(password=PASSWORD, host=OTHER_HOST)
    config_entry.add_to_hass(hass)
    assert await hass.config_entries.async_setup(config_entry.entry_id)
    await hass.async_block_till_done()
    result = await _start_reconfigure(hass, config_entry)

    result = await hass.config_entries.flow.async_configure(
        result["flow_id"], {CONF_HOST: OTHER_HOST, CONF_PORT: PORT}
    )
    await hass.async_block_till_done()

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "reconfigure_successful"
    assert config_entry.data == {**ENTRY_DATA, CONF_HOST: OTHER_HOST}
    assert config_entry.state is ConfigEntryState.LOADED
    await until(hass, closed(fake_gateway))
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
        password=PASSWORD, host=OTHER_HOST, serial_number=serial_number
    )
    if error == "cannot_connect":
        other.set_unreachable(True)
    config_entry.add_to_hass(hass)
    assert await hass.config_entries.async_setup(config_entry.entry_id)
    await hass.async_block_till_done()
    result = await _start_reconfigure(hass, config_entry)

    result = await hass.config_entries.flow.async_configure(
        result["flow_id"], {CONF_HOST: OTHER_HOST, CONF_PORT: PORT}
    )
    await hass.async_block_till_done()

    assert result["type"] is FlowResultType.FORM
    assert result["errors"] == {"base": error}
    assert config_entry.data == ENTRY_DATA
    # Back on the old address.
    assert config_entry.state is ConfigEntryState.LOADED
    await until(hass, closed(other))
    other.close()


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
        CONF_LANGUAGE: "de",
        CONF_POLL_INTERVAL: 60,
        CONF_EXPERT: False,
        CONF_READ_ONLY: False,
    }

    result = await hass.config_entries.options.async_configure(
        result["flow_id"],
        {
            CONF_LANGUAGE: "en",
            CONF_POLL_INTERVAL: 120.0,
            CONF_EXPERT: True,
            CONF_READ_ONLY: True,
        },
    )
    await hass.async_block_till_done()

    assert result["type"] is FlowResultType.CREATE_ENTRY
    assert config_entry.options == {
        CONF_LANGUAGE: "en",
        CONF_POLL_INTERVAL: 120,
        CONF_EXPERT: True,
        CONF_READ_ONLY: True,
    }
    # Reloaded with the new options: a new session, detected in English, read-only.
    assert config_entry.state is ConfigEntryState.LOADED
    assert config_entry.runtime_data.language == "en"
    assert config_entry.runtime_data.read_only
    assert fake_gateway.stats()["logons"] == 2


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
