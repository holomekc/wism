"""Helpers shared by setup, the hub and the config flow."""

from __future__ import annotations

import logging
from typing import TYPE_CHECKING

from homeassistant.const import CONF_HOST
from homeassistant.core import callback
from homeassistant.helpers import issue_registry as ir

from .const import CLOSE_TIMEOUT, DOMAIN, FALLBACK_LANGUAGE
from .gateway import WismError

if TYPE_CHECKING:
    from collections.abc import Sequence

    from homeassistant.config_entries import ConfigEntry
    from homeassistant.core import HomeAssistant

    from .gateway import Gateway

_LOGGER = logging.getLogger(__name__)


def resolve_language(
    configured: str | None, home_assistant: str, available: Sequence[str]
) -> str:
    """The configured language, else Home Assistant's, else en; if the catalog has it."""
    for candidate in (configured, home_assistant, home_assistant.split("-", 1)[0]):
        if candidate and candidate in available:
            return candidate
    return FALLBACK_LANGUAGE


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


@callback
def async_delete_wrong_gateway_issue(hass: HomeAssistant, entry: ConfigEntry) -> None:
    """The entry's address answers with the configured gateway again."""
    ir.async_delete_issue(hass, DOMAIN, _wrong_gateway_issue_id(entry))
