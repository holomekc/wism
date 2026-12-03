"""Writable option lists."""

from __future__ import annotations

from typing import TYPE_CHECKING

from homeassistant.components.select import SelectEntity
from homeassistant.const import Platform

from .entity import WismEntity, option_text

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
    """A writable WOLF option list; options are the catalog's translated texts."""

    def __init__(
        self, entry: WismConfigEntry, device: Device, description: WolfEntity
    ) -> None:
        """Initialize."""
        super().__init__(entry, device, description)
        options = description.options or {}
        self._keys = {text: key for key, text in options.items()}
        self._attr_options = list(options.values())

    @property
    def current_option(self) -> str | None:
        """Text of the current option key."""
        return option_text(self._description, self._state)

    async def async_select_option(self, option: str) -> None:
        """Write the option's key, which does not depend on the language."""
        await self._async_write(str(self._keys[option]))
