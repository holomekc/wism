"""WOLF ISM7 / WOLF Link gateways, locally, through the wism library."""

from __future__ import annotations

import asyncio
import logging
from typing import TYPE_CHECKING, NoReturn

from homeassistant.config_entries import ConfigEntryState
from homeassistant.const import (
    CONF_HOST,
    CONF_PASSWORD,
    CONF_PORT,
    EVENT_HOMEASSISTANT_STOP,
)
from homeassistant.exceptions import ConfigEntryAuthFailed, ConfigEntryNotReady
from homeassistant.helpers import (
    device_registry as dr,
    entity_registry as er,
    issue_registry as ir,
)

from .const import (
    CLOSE_TIMEOUT,
    CONF_EXPERT,
    CONF_LANGUAGE,
    CONF_POLL_INTERVAL,
    CONF_READ_ONLY,
    CONNECT_TIMEOUT,
    DEFAULT_EXPERT,
    DEFAULT_POLL_INTERVAL,
    DEFAULT_READ_ONLY,
    DOMAIN,
    FALLBACK_LANGUAGE,
    MANUFACTURER,
    PLATFORMS,
)
from .entity import device_identifier, gateway_identifier
from .gateway import (
    REASON_BUSY,
    REASON_INVALID_CREDENTIALS,
    LogonRefused,
    WismError,
    async_connect,
    async_get_catalog,
    retry_after,
)
from .hub import WismConfigEntry, WismHub, WismRuntime

if TYPE_CHECKING:
    from collections.abc import Sequence

    from homeassistant.core import Event, HomeAssistant

    from .gateway import Gateway, Installation

__all__ = ["WismConfigEntry", "async_setup_entry", "async_unload_entry"]

_LOGGER = logging.getLogger(__name__)


async def async_setup_entry(hass: HomeAssistant, entry: WismConfigEntry) -> bool:
    """Connect, detect and start serving."""
    catalog = await async_get_catalog(hass)
    language = resolve_language(
        entry.options.get(CONF_LANGUAGE), hass.config.language, catalog.languages
    )
    gateway = await _async_connect(hass, entry)
    hub = WismHub(hass, entry, gateway)
    try:
        if gateway.info.identity != entry.unique_id:
            raise ConfigEntryNotReady(
                translation_domain=DOMAIN, translation_key="wrong_gateway"
            )
        installation = await gateway.detect(
            catalog,
            language=language,
            expert=entry.options.get(CONF_EXPERT, DEFAULT_EXPERT),
        )
        entry.runtime_data = WismRuntime(
            gateway=gateway,
            catalog=catalog,
            installation=installation,
            hub=hub,
            language=language,
            read_only=entry.options.get(CONF_READ_ONLY, DEFAULT_READ_ONLY),
        )
        detected = _async_register_devices(hass, entry, gateway, installation)
        await gateway.start(
            installation,
            poll_interval=entry.options.get(CONF_POLL_INTERVAL, DEFAULT_POLL_INTERVAL),
        )
        entry.async_create_background_task(
            hass, hub.async_run(), f"{DOMAIN} changes {entry.title}"
        )
        await hass.config_entries.async_forward_entry_setups(entry, PLATFORMS)
    except WismError as err:
        hub.async_closing()
        await async_close(gateway)
        _raise_not_ready("cannot_connect", err)
    except BaseException:
        hub.async_closing()
        await async_close(gateway)
        raise

    async def _async_stop(_: Event) -> None:
        hub.async_closing()
        await async_close(gateway)

    entry.async_on_unload(
        hass.bus.async_listen_once(EVENT_HOMEASSISTANT_STOP, _async_stop)
    )
    _async_remove_stale_entities(hass, entry, detected)
    return True


async def async_unload_entry(hass: HomeAssistant, entry: WismConfigEntry) -> bool:
    """Unload the platforms and close the session."""
    unloaded = await hass.config_entries.async_unload_platforms(entry, PLATFORMS)
    if unloaded:
        entry.runtime_data.hub.async_closing()
        await async_close(entry.runtime_data.gateway)
    return unloaded


async def async_remove_config_entry_device(
    hass: HomeAssistant, entry: WismConfigEntry, device: dr.DeviceEntry
) -> bool:
    """Allow removing devices that the last detection did not find."""
    if entry.state is not ConfigEntryState.LOADED:
        return True
    detected = {(DOMAIN, gateway_identifier(entry))} | {
        (DOMAIN, device_identifier(entry, wolf.slug))
        for wolf in entry.runtime_data.installation.devices
    }
    return not device.identifiers & detected


async def async_close(gateway: Gateway) -> None:
    """Close the session, bounded; never raises."""
    try:
        async with asyncio.timeout(CLOSE_TIMEOUT):
            await gateway.close()
    except TimeoutError:
        _LOGGER.warning("Closing the gateway session timed out")
    except WismError as err:
        _LOGGER.warning("Closing the gateway session failed: %s", err)


def resolve_language(
    configured: str | None, home_assistant: str, available: Sequence[str]
) -> str:
    """The configured language, else Home Assistant's, else en; if the catalog has it."""
    for candidate in (configured, home_assistant, home_assistant.split("-", 1)[0]):
        if candidate and candidate in available:
            return candidate
    return FALLBACK_LANGUAGE


async def _async_connect(hass: HomeAssistant, entry: WismConfigEntry) -> Gateway:
    issue_id = f"already_connected_{entry.entry_id}"
    try:
        gateway = await async_connect(
            entry.data[CONF_HOST],
            entry.data[CONF_PORT],
            entry.data[CONF_PASSWORD],
            CONNECT_TIMEOUT,
        )
    except LogonRefused as err:
        if err.reason == REASON_INVALID_CREDENTIALS:
            raise ConfigEntryAuthFailed(
                translation_domain=DOMAIN, translation_key="invalid_auth"
            ) from err
        if err.reason == REASON_BUSY:
            ir.async_create_issue(
                hass,
                DOMAIN,
                issue_id,
                is_fixable=False,
                severity=ir.IssueSeverity.WARNING,
                translation_key="already_connected",
                translation_placeholders={"title": entry.title},
            )
            _raise_not_ready("already_connected", err)
        _raise_not_ready("cannot_connect", err)
    except WismError as err:
        _raise_not_ready("cannot_connect", err)
    ir.async_delete_issue(hass, DOMAIN, issue_id)
    return gateway


def _raise_not_ready(translation_key: str, err: WismError) -> NoReturn:
    not_ready = ConfigEntryNotReady(
        translation_domain=DOMAIN,
        translation_key=translation_key,
        translation_placeholders={"error": str(err)},
    )
    # Home Assistant 2026.12+ waits at least this long; older versions ignore it.
    not_ready.retry_after = retry_after(err)  # type: ignore[attr-defined,unused-ignore]
    raise not_ready from err


def _async_register_devices(
    hass: HomeAssistant,
    entry: WismConfigEntry,
    gateway: Gateway,
    installation: Installation,
) -> set[str]:
    """Register the gateway as hub device and the WOLF devices behind it.

    Returns the registry ids of the detected WOLF devices.
    """
    registry = dr.async_get(hass)
    hub = registry.async_get_or_create(
        config_entry_id=entry.entry_id,
        identifiers={(DOMAIN, gateway_identifier(entry))},
        manufacturer=MANUFACTURER,
        model=gateway.info.type,
        name=entry.title,
        sw_version=gateway.info.firmware,
    )
    ids = {
        wolf.slug: registry.async_get_or_create(
            config_entry_id=entry.entry_id,
            identifiers={(DOMAIN, device_identifier(entry, wolf.slug))},
            manufacturer=MANUFACTURER,
            model=wolf.model,
            name=wolf.name,
            sw_version=wolf.sw_version,
        ).id
        for wolf in installation.devices
    }
    # Second pass: a parent may be listed after its child.
    for wolf in installation.devices:
        parent = ids.get(wolf.via, hub.id) if wolf.via else hub.id
        registry.async_update_device(ids[wolf.slug], via_device_id=parent)
    return set(ids.values())


def _async_remove_stale_entities(
    hass: HomeAssistant, entry: WismConfigEntry, detected: set[str]
) -> None:
    """Remove entities of detected devices that are no longer served.

    That happens when installer parameters are switched off or read-only mode moves a
    parameter to another platform. Entities of devices missing from this detection stay,
    so a device that did not answer once does not lose its customizations.
    """
    runtime = entry.runtime_data
    served = {
        (platform, f"{device_identifier(entry, wolf.slug)}_{entity.key}")
        for wolf in runtime.installation.devices
        for entity in wolf.entities
        if (platform := runtime.platform_of(entity)) is not None
    }
    entities = er.async_get(hass)
    for registered in er.async_entries_for_config_entry(entities, entry.entry_id):
        if (
            registered.device_id in detected
            and (registered.domain, registered.unique_id) not in served
        ):
            _LOGGER.debug("Removing %s, no longer served", registered.entity_id)
            entities.async_remove(registered.entity_id)
