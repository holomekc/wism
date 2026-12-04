"""WOLF ISM7 / WOLF Link gateways, locally, through the wism library."""

from __future__ import annotations

import logging
from typing import TYPE_CHECKING, NoReturn

from homeassistant.config_entries import ConfigEntryState
from homeassistant.const import (
    CONF_HOST,
    CONF_PASSWORD,
    CONF_PORT,
    EVENT_HOMEASSISTANT_STOP,
)
from homeassistant.exceptions import (
    ConfigEntryAuthFailed,
    ConfigEntryError,
    ConfigEntryNotReady,
)
from homeassistant.helpers import (
    device_registry as dr,
    entity_registry as er,
    issue_registry as ir,
    translation,
)

from .const import (
    CATALOG_LANGUAGE,
    CONF_EXPERT,
    CONF_FAST_SAMPLING,
    CONF_LANGUAGE,
    CONF_MEASURED_SAMPLING,
    CONF_READ_ONLY,
    CONF_SAMPLING_OVERRIDES,
    CONF_SLOW_SAMPLING,
    CONNECT_TIMEOUT,
    DEFAULT_EXPERT,
    DEFAULT_FAST_SAMPLING,
    DEFAULT_MEASURED_SAMPLING,
    DEFAULT_READ_ONLY,
    DEFAULT_SLOW_SAMPLING,
    DOMAIN,
    ENTITY_ID_LANGUAGE,
    MANUFACTURER,
    PLATFORMS,
)
from .entity import device_identifier, gateway_identifier
from .gateway import (
    REASON_BUSY,
    REASON_INVALID_CREDENTIALS,
    CatalogError,
    LogonRefused,
    WismError,
    async_connect,
    async_get_catalog,
    async_release_catalog,
)
from .helpers import (
    already_connected_issue_id,
    async_close_quietly,
    async_create_wrong_gateway_issue,
    async_delete_issues,
    async_delete_wrong_gateway_issue,
    async_remember_identities,
    is_same_gateway,
)
from .hub import WismConfigEntry, WismHub, WismRuntime

if TYPE_CHECKING:
    from homeassistant.core import Event, HomeAssistant

    from .gateway import Device, Gateway, Installation

__all__ = [
    "WismConfigEntry",
    "async_migrate_entry",
    "async_remove_config_entry_device",
    "async_remove_entry",
    "async_setup_entry",
    "async_unload_entry",
]

_LOGGER = logging.getLogger(__name__)


_USING_CATALOG = frozenset(
    {
        ConfigEntryState.LOADED,
        ConfigEntryState.SETUP_IN_PROGRESS,
        ConfigEntryState.SETUP_RETRY,
    }
)


async def async_migrate_entry(hass: HomeAssistant, entry: WismConfigEntry) -> bool:
    """1.2: the language option is gone, names follow Home Assistant's language."""
    if entry.version > 1:
        # A downgrade from a future version.
        return False
    if entry.minor_version < 2:
        options = {k: v for k, v in entry.options.items() if k != CONF_LANGUAGE}
        hass.config_entries.async_update_entry(entry, options=options, minor_version=2)
    return True


async def async_setup_entry(hass: HomeAssistant, entry: WismConfigEntry) -> bool:
    """Connect, detect and start serving."""
    try:
        catalog = await async_get_catalog(hass)
    except CatalogError as err:
        raise ConfigEntryError(
            translation_domain=DOMAIN,
            translation_key="catalog_error",
            translation_placeholders={"error": str(err)},
        ) from err
    english = await _async_english_names(hass)
    gateway = await _async_connect(hass, entry)
    hub = WismHub(hass, entry, gateway)
    try:
        if not is_same_gateway(entry, gateway.info):
            # Retrying would only find the other gateway again: the user has to point the
            # entry at the right address (reconfigure).
            async_create_wrong_gateway_issue(hass, entry)
            raise ConfigEntryError(
                translation_domain=DOMAIN, translation_key="wrong_gateway"
            )
        async_delete_wrong_gateway_issue(hass, entry)
        async_remember_identities(hass, entry, gateway.info)
        installation = await gateway.detect(
            catalog,
            language=CATALOG_LANGUAGE,
            expert=entry.options.get(CONF_EXPERT, DEFAULT_EXPERT),
        )
        entry.runtime_data = WismRuntime(
            gateway=gateway,
            catalog=catalog,
            installation=installation,
            hub=hub,
            english=english,
            read_only=entry.options.get(CONF_READ_ONLY, DEFAULT_READ_ONLY),
        )
        detected = _async_register_devices(hass, entry, gateway, installation)
        await _async_start(entry, gateway, installation)
        entry.async_create_background_task(
            hass, hub.async_run(), f"{DOMAIN} changes {entry.title}"
        )
        await hass.config_entries.async_forward_entry_setups(entry, PLATFORMS)
    except WismError as err:
        hub.async_closing()
        await async_close_quietly(gateway)
        _raise_not_ready("cannot_connect", err)
    except BaseException:
        hub.async_closing()
        await async_close_quietly(gateway)
        raise

    async def _async_stop(_: Event) -> None:
        hub.async_closing()
        await async_close_quietly(gateway)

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
        await async_close_quietly(entry.runtime_data.gateway)
        # Kept while another entry uses it or is about to.
        if not any(
            other.entry_id != entry.entry_id and other.state in _USING_CATALOG
            for other in hass.config_entries.async_entries(DOMAIN)
        ):
            async_release_catalog(hass)
    return unloaded


async def async_remove_config_entry_device(
    hass: HomeAssistant, entry: WismConfigEntry, device: dr.DeviceEntry
) -> bool:
    """Allow removing WOLF devices that the last detection did not find.

    The gateway device belongs to the entry and is never removable on its own.
    """
    gateway = (DOMAIN, gateway_identifier(entry))
    if gateway in device.identifiers:
        return False
    if entry.state is not ConfigEntryState.LOADED:
        return True
    detected = {
        (DOMAIN, device_identifier(entry, wolf.slug))
        for wolf in entry.runtime_data.installation.devices
    }
    return not device.identifiers & detected


async def async_remove_entry(hass: HomeAssistant, entry: WismConfigEntry) -> None:
    """The entry is deleted: its repair issues go with it."""
    async_delete_issues(hass, entry)


async def _async_english_names(hass: HomeAssistant) -> dict[str, str]:
    """The English entity and device names, which entity ids are made from.

    Also loads the device names in Home Assistant's language, which the device registry
    takes from the cache.
    """
    await translation.async_get_translations(
        hass, hass.config.language, "device", {DOMAIN}
    )
    return {
        **await translation.async_get_translations(
            hass, ENTITY_ID_LANGUAGE, "entity", {DOMAIN}
        ),
        **await translation.async_get_translations(
            hass, ENTITY_ID_LANGUAGE, "device", {DOMAIN}
        ),
    }


async def _async_start(
    entry: WismConfigEntry, gateway: Gateway, installation: Installation
) -> None:
    """Serve with the sampling options; overrides of values not served are left out."""
    options = entry.options
    served = {
        f"{device.slug}/{entity.key}"
        for device in installation.devices
        for entity in device.entities
    }
    overrides = {
        value: sampling
        for value, sampling in options.get(CONF_SAMPLING_OVERRIDES, {}).items()
        if value in served
    }
    await gateway.start(
        installation,
        fast_sampling=int(options.get(CONF_FAST_SAMPLING, DEFAULT_FAST_SAMPLING)),
        measured_sampling=int(
            options.get(CONF_MEASURED_SAMPLING, DEFAULT_MEASURED_SAMPLING)
        ),
        slow_sampling=int(options.get(CONF_SLOW_SAMPLING, DEFAULT_SLOW_SAMPLING)),
        overrides=overrides,
    )


async def _async_connect(hass: HomeAssistant, entry: WismConfigEntry) -> Gateway:
    issue_id = already_connected_issue_id(entry)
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
    # Home Assistant 2026.12 takes `retry_after` as an argument and waits at least that
    # long. The test harness is still on 2026.10, which lacks the argument, so set the
    # attribute that 2026.12 reads (switch to the argument with the next harness).
    not_ready.retry_after = err.retry_after  # type: ignore[attr-defined,unused-ignore]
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
        wolf.slug: _async_register_device(registry, entry, wolf).id
        for wolf in installation.devices
    }
    # `via` is set by the library (a mixer circuit under its mixer module, hot water under
    # the heat generator); a second pass, so the order of the devices does not matter.
    for wolf in installation.devices:
        parent = ids.get(wolf.via, hub.id) if wolf.via else hub.id
        registry.async_update_device(ids[wolf.slug], via_device_id=parent)
    return set(ids.values())


def _async_register_device(
    registry: dr.DeviceRegistry, entry: WismConfigEntry, wolf: Device
) -> dr.DeviceEntry:
    """A WOLF device, named in Home Assistant's language.

    Names without a translation key (template names such as `SM1`) read the same in every
    language: they are taken from the catalog.
    """
    identifiers = {(DOMAIN, device_identifier(entry, wolf.slug))}
    if wolf.translation_key is None:
        return registry.async_get_or_create(
            config_entry_id=entry.entry_id,
            identifiers=identifiers,
            manufacturer=MANUFACTURER,
            model=wolf.model,
            name=wolf.name,
            sw_version=wolf.sw_version,
        )
    return registry.async_get_or_create(
        config_entry_id=entry.entry_id,
        identifiers=identifiers,
        manufacturer=MANUFACTURER,
        model=wolf.model,
        sw_version=wolf.sw_version,
        translation_key=wolf.translation_key,
        translation_placeholders=wolf.translation_placeholders,
    )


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
