"""Writable option lists."""

from __future__ import annotations

from typing import TYPE_CHECKING

from homeassistant.components.select import SelectEntity
from homeassistant.const import Platform

from .entity import WismEntity, option_key, state_keys

if TYPE_CHECKING:
    from homeassistant.core import HomeAssistant
    from homeassistant.helpers.entity_platform import AddConfigEntryEntitiesCallback

    from .gateway import Device, Entity as WolfEntity
    from .hub import WismConfigEntry

PARALLEL_UPDATES = 0


async def async_setup_entry(
    hass: HomeAssistant,
    entry: WismConfigEntry,
    async_add_entities: AddConfigEntryEntitiesCallback,
) -> None:
    """Add the selects of all detected devices."""
    async_add_entities(
        WismSelect(entry, device, description)
        for device, description in entry.runtime_data.entities(Platform.SELECT)
    )


class WismSelect(WismEntity, SelectEntity):
    """A writable WOLF option list; options are language-neutral state keys."""

    _platform = Platform.SELECT

    def __init__(
        self, entry: WismConfigEntry, device: Device, description: WolfEntity
    ) -> None:
        """Initialize."""
        super().__init__(entry, device, description)
        self._states = state_keys(description)
        self._keys = {state: key for key, state in self._states.items()}
        self._attr_options = list(self._states.values())

    @property
    def current_option(self) -> str | None:
        """State key of the current option key."""
        key = option_key(self._state)
        return None if key is None else self._states.get(key)

    async def async_select_option(self, option: str) -> None:
        """Write the option key of the state key."""
        await self._async_write(str(self._keys[option]))
