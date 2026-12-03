"""Config flow: user step, reauth and options."""

from __future__ import annotations

from homeassistant import config_entries
from homeassistant.const import CONF_HOST, CONF_PASSWORD, CONF_PORT
from homeassistant.core import HomeAssistant
from homeassistant.data_entry_flow import FlowResultType
import pytest
from pytest_homeassistant_custom_component.common import MockConfigEntry

from custom_components.wism.const import (
    CONF_EXPERT,
    CONF_LANGUAGE,
    CONF_POLL_INTERVAL,
    CONF_READ_ONLY,
    DOMAIN,
)

from . import fake_wism
from .conftest import ENTRY_DATA, HOST, IDENTITY, PASSWORD, ConnectRecorder

USER_INPUT = {CONF_HOST: HOST, CONF_PORT: 9092, CONF_PASSWORD: PASSWORD}


async def _start_user_flow(hass: HomeAssistant) -> str:
    result = await hass.config_entries.flow.async_init(
        DOMAIN, context={"source": config_entries.SOURCE_USER}
    )
    assert result["type"] is FlowResultType.FORM
    assert result["step_id"] == "user"
    assert result["errors"] == {}
    return result["flow_id"]


async def test_user_flow_creates_entry(
    hass: HomeAssistant, wism_connect: ConnectRecorder
) -> None:
    flow_id = await _start_user_flow(hass)

    result = await hass.config_entries.flow.async_configure(flow_id, USER_INPUT)

    assert result["type"] is FlowResultType.CREATE_ENTRY
    assert result["title"] == "WOLF ISM7"
    assert result["data"] == ENTRY_DATA
    assert result["result"].unique_id == IDENTITY
    assert wism_connect.calls[0] == {
        "host": HOST,
        "password": PASSWORD,
        "port": 9092,
        "timeout": 30.0,
    }
    # The gateway accepts one client: the flow must hand the session back.
    assert wism_connect.gateways[0].close_count == 1


@pytest.mark.parametrize(
    ("error", "expected"),
    [
        (fake_wism.GatewayUnreachable("timeout"), "cannot_connect"),
        (fake_wism.LogonRefused("invalid_credentials"), "invalid_auth"),
        (fake_wism.LogonRefused("busy", retry_after=300.0), "already_connected"),
        (fake_wism.LogonRefused("something_new"), "cannot_connect"),
        (fake_wism.TlsError("handshake"), "tls_error"),
        (fake_wism.GatewayError("rejected"), "cannot_connect"),
        (RuntimeError("bug"), "unknown"),
    ],
)
async def test_user_flow_errors_then_recovers(
    hass: HomeAssistant,
    wism_connect: ConnectRecorder,
    error: BaseException,
    expected: str,
) -> None:
    flow_id = await _start_user_flow(hass)
    wism_connect.error = error

    result = await hass.config_entries.flow.async_configure(flow_id, USER_INPUT)

    assert result["type"] is FlowResultType.FORM
    assert result["errors"] == {"base": expected}

    wism_connect.error = None
    result = await hass.config_entries.flow.async_configure(flow_id, USER_INPUT)
    assert result["type"] is FlowResultType.CREATE_ENTRY


async def test_user_flow_aborts_for_configured_gateway(
    hass: HomeAssistant, wism_connect: ConnectRecorder, config_entry: MockConfigEntry
) -> None:
    """Same gateway under a new address: abort and remember the new address."""
    config_entry.add_to_hass(hass)
    flow_id = await _start_user_flow(hass)

    result = await hass.config_entries.flow.async_configure(
        flow_id, {**USER_INPUT, CONF_HOST: "192.0.2.20"}
    )

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "already_configured"
    assert config_entry.data[CONF_HOST] == "192.0.2.20"
    assert wism_connect.gateway.close_count == 1


async def test_user_flow_aborts_for_configured_host_without_connecting(
    hass: HomeAssistant, wism_connect: ConnectRecorder, config_entry: MockConfigEntry
) -> None:
    """A configured gateway is busy with its entry: do not try a second client."""
    config_entry.add_to_hass(hass)
    flow_id = await _start_user_flow(hass)

    result = await hass.config_entries.flow.async_configure(flow_id, USER_INPUT)

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "already_configured"
    assert wism_connect.calls == []


async def test_reauth_updates_password(
    hass: HomeAssistant, wism_connect: ConnectRecorder, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)
    result = await config_entry.start_reauth_flow(hass)
    assert result["type"] is FlowResultType.FORM
    assert result["step_id"] == "reauth_confirm"

    wism_connect.error = fake_wism.LogonRefused("invalid_credentials")
    result = await hass.config_entries.flow.async_configure(
        result["flow_id"], {CONF_PASSWORD: "still-wrong"}
    )
    assert result["type"] is FlowResultType.FORM
    assert result["errors"] == {"base": "invalid_auth"}

    wism_connect.error = None
    result = await hass.config_entries.flow.async_configure(
        result["flow_id"], {CONF_PASSWORD: "new-secret"}
    )
    await hass.async_block_till_done()

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "reauth_successful"
    assert config_entry.data[CONF_PASSWORD] == "new-secret"
    assert wism_connect.calls[1]["host"] == HOST


async def test_reauth_rejects_other_gateway(
    hass: HomeAssistant, wism_connect: ConnectRecorder, config_entry: MockConfigEntry
) -> None:
    config_entry.add_to_hass(hass)
    result = await config_entry.start_reauth_flow(hass)
    wism_connect.configure = lambda gw: setattr(
        gw, "info", fake_wism.GatewayInfo(identity="ffeeddccbbaa")
    )

    result = await hass.config_entries.flow.async_configure(
        result["flow_id"], {CONF_PASSWORD: "new-secret"}
    )

    assert result["type"] is FlowResultType.ABORT
    assert result["reason"] == "wrong_gateway"
    assert config_entry.data[CONF_PASSWORD] == PASSWORD
    assert wism_connect.gateway.close_count == 1


async def test_options_flow(
    hass: HomeAssistant, wism_connect: ConnectRecorder, config_entry: MockConfigEntry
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
            CONF_POLL_INTERVAL: 120,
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
    # Reloaded with the new options: old session closed, new one detected in English.
    assert wism_connect.gateways[0].close_count == 1
    assert wism_connect.gateway.detect_calls[-1]["language"] == "en"
    assert wism_connect.gateway.detect_calls[-1]["expert"] is True
    assert wism_connect.gateway.start_calls[-1]["poll_interval"] == 120
