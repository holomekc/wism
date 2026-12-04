"""Writable on/off parameters."""

from __future__ import annotations

from typing import TYPE_CHECKING, Any

from homeassistant.components.switch import SwitchEntity
from homeassistant.const import Platform

from .entity import WismEntity, on_off

if TYPE_CHECKING:
    from homeassistant.core import HomeAssistant
    from homeassistant.helpers.entity_platform import AddConfigEntryEntitiesCallback

    from .hub import WismConfigEntry

PARALLEL_UPDATES = 0


async def async_setup_entry(
    hass: HomeAssistant,
    entry: WismConfigEntry,
    async_add_entities: AddConfigEntryEntitiesCallback,
) -> None:
    """Add the switches of all detected devices."""
    async_add_entities(
        WismSwitch(entry, device, description)
        for device, description in entry.runtime_data.entities(Platform.SWITCH)
    )


class WismSwitch(WismEntity, SwitchEntity):
    """A writable WOLF on/off parameter."""

    _platform = Platform.SWITCH

    @property
    def is_on(self) -> bool | None:
        """On, off or unknown."""
        return on_off(self._state)

    async def async_turn_on(self, **kwargs: Any) -> None:
        """Write 1."""
        await self._async_write("1")

    async def async_turn_off(self, **kwargs: Any) -> None:
        """Write 0."""
        await self._async_write("0")
