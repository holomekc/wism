"""Helpers shared by setup, the hub and the config flow."""

from __future__ import annotations

import logging
from typing import TYPE_CHECKING

from homeassistant.const import CONF_HOST
from homeassistant.core import callback
from homeassistant.helpers import issue_registry as ir

from .const import CLOSE_TIMEOUT, CONF_IDENTITIES, DOMAIN
from .gateway import WismError

if TYPE_CHECKING:
    from homeassistant.config_entries import ConfigEntry
    from homeassistant.core import HomeAssistant

    from .gateway import Gateway, GatewayInfo

_LOGGER = logging.getLogger(__name__)


async def async_close_quietly(gateway: Gateway) -> None:
    """Close the session, bounded by the library; never raises."""
    try:
        await gateway.close(timeout=CLOSE_TIMEOUT)
    except WismError as err:
        _LOGGER.warning("Closing the gateway session failed: %s", err)


def _wrong_gateway_issue_id(entry: ConfigEntry) -> str:
    return f"wrong_gateway_{entry.entry_id}"


@callback
def async_create_wrong_gateway_issue(hass: HomeAssistant, entry: ConfigEntry) -> None:
    """A different gateway answers at the entry's address: the user has to reconfigure."""
    ir.async_create_issue(
        hass,
        DOMAIN,
        _wrong_gateway_issue_id(entry),
        is_fixable=False,
        severity=ir.IssueSeverity.ERROR,
        translation_key="wrong_gateway",
        translation_placeholders={"title": entry.title, "host": entry.data[CONF_HOST]},
    )


def _gateway_offline_issue_id(entry: ConfigEntry) -> str:
    return f"gateway_offline_{entry.entry_id}"


@callback
def async_create_gateway_offline_issue(
    hass: HomeAssistant, entry: ConfigEntry, error: str
) -> None:
    """The gateway has been offline for a while; `error` says why (updated if it exists)."""
    ir.async_create_issue(
        hass,
        DOMAIN,
        _gateway_offline_issue_id(entry),
        is_fixable=False,
        severity=ir.IssueSeverity.ERROR,
        translation_key="gateway_offline",
        translation_placeholders={"title": entry.title, "error": error},
    )


@callback
def async_delete_gateway_offline_issue(hass: HomeAssistant, entry: ConfigEntry) -> None:
    """The gateway is online again."""
    ir.async_delete_issue(hass, DOMAIN, _gateway_offline_issue_id(entry))


@callback
def async_delete_wrong_gateway_issue(hass: HomeAssistant, entry: ConfigEntry) -> None:
    """The entry's address answers with the configured gateway again."""
    ir.async_delete_issue(hass, DOMAIN, _wrong_gateway_issue_id(entry))


def known_identities(entry: ConfigEntry) -> set[str]:
    """Every id the entry's gateway was recognized by, its unique id included."""
    return {entry.unique_id or "", *entry.data.get(CONF_IDENTITIES, ())} - {""}


def is_same_gateway(entry: ConfigEntry, info: GatewayInfo) -> bool:
    """Whether the gateway that answers is the entry's, by any of its identities.

    A firmware update that adds a serial number changes `info.identity`; the MAC address's
    id stays among `info.identities`.
    """
    return not known_identities(entry).isdisjoint(info.identities)


def identities_data(entry: ConfigEntry, info: GatewayInfo) -> dict[str, list[str]]:
    """Entry data with the gateway's current identities added to the stored ones."""
    stored = list(entry.data.get(CONF_IDENTITIES, ()))
    return {CONF_IDENTITIES: stored + [i for i in info.identities if i not in stored]}


@callback
def async_remember_identities(
    hass: HomeAssistant, entry: ConfigEntry, info: GatewayInfo
) -> None:
    """Store identities the gateway has gained; never touches the unique id."""
    data = identities_data(entry, info)
    if data[CONF_IDENTITIES] != entry.data.get(CONF_IDENTITIES):
        hass.config_entries.async_update_entry(entry, data={**entry.data, **data})


@callback
def async_delete_issues(hass: HomeAssistant, entry: ConfigEntry) -> None:
    """The entry is gone: so are its repair issues."""
    ir.async_delete_issue(hass, DOMAIN, already_connected_issue_id(entry))
    ir.async_delete_issue(hass, DOMAIN, _wrong_gateway_issue_id(entry))
    async_delete_gateway_offline_issue(hass, entry)


def already_connected_issue_id(entry: ConfigEntry) -> str:
    """Raised while another client holds the gateway."""
    return f"already_connected_{entry.entry_id}"
