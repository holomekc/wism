"""Base entity: one WOLF parameter of one WOLF device."""

from __future__ import annotations

from collections import Counter
from decimal import Decimal
from typing import TYPE_CHECKING

from homeassistant.const import EntityCategory
from homeassistant.helpers.device_registry import DeviceInfo
from homeassistant.helpers.entity import Entity

from .const import DOMAIN

if TYPE_CHECKING:
    from homeassistant.config_entries import ConfigEntry

    from .gateway import Device, Entity as WolfEntity, State
    from .hub import WismConfigEntry, WismHub


def gateway_identifier(entry: ConfigEntry) -> str:
    """Device registry identifier of the gateway: its identity (the entry's unique id)."""
    # The config flow always sets the unique id; the fallback only satisfies typing.
    return entry.unique_id or entry.entry_id


def device_identifier(entry: ConfigEntry, slug: str) -> str:
    """Device registry identifier of a WOLF device; prefix of its entities' unique ids."""
    return f"{gateway_identifier(entry)}_{slug}"


class WismEntity(Entity):
    """Common behaviour: names from the catalog, push updates, availability."""

    _attr_has_entity_name = True
    _attr_should_poll = False
    # Sensors and binary sensors cannot be configuration entities.
    _allow_config_category = True

    def __init__(
        self, entry: WismConfigEntry, device: Device, description: WolfEntity
    ) -> None:
        """Initialize from the library's description."""
        self._hub: WismHub = entry.runtime_data.hub
        self._device_slug = device.slug
        self._key = description.key
        self._description = description
        identifier = device_identifier(entry, device.slug)
        self._attr_unique_id = f"{identifier}_{description.key}"
        self._attr_name = description.name
        self._attr_entity_registry_enabled_default = description.enabled_by_default
        self._attr_entity_category = self._category(description.entity_category)
        # The device itself is registered at setup, with its via device.
        self._attr_device_info = DeviceInfo(identifiers={(DOMAIN, identifier)})

    def _category(self, category: str | None) -> EntityCategory | None:
        if category == EntityCategory.CONFIG and not self._allow_config_category:
            return EntityCategory.DIAGNOSTIC
        try:
            return EntityCategory(category) if category else None
        except ValueError:
            return None

    @property
    def available(self) -> bool:
        """Available while the library's session is online."""
        return self._hub.online

    @property
    def _state(self) -> State:
        return self._hub.state(self._device_slug, self._key)

    async def async_added_to_hass(self) -> None:
        """Subscribe to this entity's changes."""
        self.async_on_remove(
            self._hub.async_add_listener(
                self._device_slug, self._key, self.async_write_ha_state
            )
        )

    async def _async_write(self, payload: str) -> None:
        await self._hub.async_write(self._device_slug, self._key, payload)


def option_labels(description: WolfEntity) -> dict[int, str]:
    """Option key to the text shown in Home Assistant, unique per entity.

    Some WOLF option lists use the same text for several keys. Home Assistant identifies an
    option by its text, so repeated texts get their key appended.
    """
    options = description.options or {}
    seen = Counter(options.values())
    return {
        key: text if seen[text] == 1 else f"{text} ({key})"
        for key, text in options.items()
    }


def option_key(state: State) -> int | None:
    """The option key of a state, None if it is none."""
    if isinstance(state, bool):
        return None
    if isinstance(state, Decimal) and state == state.to_integral_value():
        return int(state)
    if isinstance(state, int):
        return state
    return None


def on_off(state: State) -> bool | None:
    """On, off, or None for no value and for values that are not on/off."""
    return state if isinstance(state, bool) else None
