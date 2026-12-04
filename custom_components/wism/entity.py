"""Base entity: one WOLF parameter of one WOLF device."""

from __future__ import annotations

from decimal import Decimal
from typing import TYPE_CHECKING, ClassVar

from homeassistant.const import EntityCategory, Platform
from homeassistant.helpers.device_registry import DeviceInfo
from homeassistant.helpers.entity import Entity
from homeassistant.util import slugify

from .const import DOMAIN

if TYPE_CHECKING:
    from collections.abc import Mapping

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
    """Common behaviour: translated names, English entity ids, push updates, availability."""

    _attr_has_entity_name = True
    _attr_should_poll = False
    # Sensors and binary sensors cannot be configuration entities.
    _allow_config_category = True
    _platform: ClassVar[Platform]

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
        if description.translation_key is None:
            # Not a parameter of the built-in catalog: no translation.
            self._attr_name = description.name
        else:
            self._attr_translation_key = description.translation_key
            self._attr_translation_placeholders = dict(
                description.translation_placeholders
            )
        if (
            object_id := english_object_id(
                entry.runtime_data.english, self._platform, device, description
            )
        ) is not None:
            # Suggested for new entities only; registered ones keep their entity id.
            self.entity_id = f"{self._platform}.{object_id}"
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


def english_object_id(
    english: Mapping[str, str],
    platform: Platform,
    device: Device,
    description: WolfEntity,
) -> str | None:
    """The object id of a new entity: its English device and entity name.

    Home Assistant would make it from the names in its own language (German entity ids in
    a German Home Assistant), and from the device name in the registry, which is in Home
    Assistant's language. The integration's entity ids are English in every language, so
    automations and templates can be shared. None if a name has no English text: Home
    Assistant decides then.
    """
    if description.translation_key is None:
        return None
    name = _english(
        english,
        f"component.{DOMAIN}.entity.{platform}.{description.translation_key}.name",
        description.translation_placeholders,
    )
    if device.translation_key is None:
        # Names without a translation read the same in every language.
        device_name: str | None = device.name
    else:
        device_name = _english(
            english,
            f"component.{DOMAIN}.device.{device.translation_key}.name",
            device.translation_placeholders,
        )
    if name is None or device_name is None:
        return None
    return slugify(f"{device_name} {name}")


def _english(
    english: Mapping[str, str], key: str, placeholders: Mapping[str, str]
) -> str | None:
    text = english.get(key)
    if text is None:
        return None
    try:
        return text.format(**placeholders)
    except KeyError, IndexError, ValueError:
        return None


def state_keys(description: WolfEntity) -> dict[int, str]:
    """Option key to state key: language-neutral, unique per entity.

    Home Assistant translates the state keys with the integration's translation files
    (`entity.<platform>.<translation key>.state.<state key>`).
    """
    return dict(description.state_keys or {})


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
