"""Diagnostics: gateway, catalog, detected devices and current states, without secrets."""

from __future__ import annotations

from collections import Counter
from typing import TYPE_CHECKING, Any

from homeassistant.components.diagnostics import async_redact_data
from homeassistant.const import CONF_HOST, CONF_PASSWORD

if TYPE_CHECKING:
    from homeassistant.core import HomeAssistant

    from .hub import WismConfigEntry

# The gateway identity is derived from its serial number or MAC address.
TO_REDACT = {
    CONF_HOST,
    CONF_PASSWORD,
    "identity",
    "identities",
    "unique_id",
    "serial",
    "serial_number",
}


async def async_get_config_entry_diagnostics(
    hass: HomeAssistant, entry: WismConfigEntry
) -> dict[str, Any]:
    """Diagnostics of one gateway."""
    runtime = entry.runtime_data
    info = runtime.gateway.info
    connection = runtime.hub.connection
    error = connection.error
    if error is not None:
        # Errors may name the host.
        error = error.replace(entry.data[CONF_HOST], "**REDACTED**")
    devices = []
    for device in runtime.installation.devices:
        platforms = Counter(
            str(platform)
            for entity in device.entities
            if (platform := runtime.platform_of(entity)) is not None
        )
        devices.append(
            {
                "slug": device.slug,
                "name": device.name,
                "model": device.model,
                "sw_version": device.sw_version,
                "via": device.via,
                "platforms": dict(sorted(platforms.items())),
                "states": {
                    key: None if state is None else str(state)
                    for key, state in runtime.hub.states(device.slug).items()
                },
            }
        )
    return async_redact_data(
        {
            "entry": {
                "unique_id": entry.unique_id,
                "data": dict(entry.data),
                "options": dict(entry.options),
            },
            "gateway": {
                "type": info.type,
                "firmware": info.firmware,
                "identity": info.identity,
                "online": runtime.hub.online,
                "connection": {
                    "reason": connection.reason,
                    "error": error,
                    "next_attempt": connection.next_attempt,
                },
            },
            "catalog": {"source": runtime.catalog.source},
            "read_only": runtime.read_only,
            "devices": devices,
            "refused_writes": list(runtime.hub.refused_writes),
        },
        TO_REDACT,
    )
