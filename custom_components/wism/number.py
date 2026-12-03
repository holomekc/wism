"""Writable numeric parameters."""

from __future__ import annotations

from decimal import Decimal
from typing import TYPE_CHECKING

from homeassistant.components.number import NumberDeviceClass, NumberEntity, NumberMode
from homeassistant.const import Platform

from .entity import WismEntity

if TYPE_CHECKING:
    from homeassistant.core import HomeAssistant
    from homeassistant.helpers.entity_platform import AddConfigEntryEntitiesCallback

    from .gateway import Device, Entity as WolfEntity
    from .hub import WismConfigEntry

# One request in flight per gateway is enforced by the library; the hub may queue writes.
PARALLEL_UPDATES = 0


async def async_setup_entry(
    hass: HomeAssistant,
    entry: WismConfigEntry,
    async_add_entities: AddConfigEntryEntitiesCallback,
) -> None:
    """Add the numbers of all detected devices."""
    async_add_entities(
        WismNumber(entry, device, description)
        for device, description in entry.runtime_data.entities(Platform.NUMBER)
    )


class WismNumber(WismEntity, NumberEntity):
    """A writable WOLF number; range and step come from the WOLF data."""

    _attr_mode = NumberMode.BOX

    def __init__(
        self, entry: WismConfigEntry, device: Device, description: WolfEntity
    ) -> None:
        """Initialize."""
        super().__init__(entry, device, description)
        self._attr_native_unit_of_measurement = description.unit
        if description.min is not None:
            self._attr_native_min_value = description.min
        if description.max is not None:
            self._attr_native_max_value = description.max
        if description.step is not None:
            self._attr_native_step = description.step
        try:
            self._attr_device_class = (
                NumberDeviceClass(description.device_class)
                if description.device_class
                else None
            )
        except ValueError:
            self._attr_device_class = None

    @property
    def native_value(self) -> float | None:
        """Current value."""
        state = self._state
        if isinstance(state, Decimal | int):
            return float(state)
        return None

    async def async_set_native_value(self, value: float) -> None:
        """Write; the library validates range and step before sending."""
        await self._async_write(format_number(value))


def format_number(value: float) -> str:
    """Plain decimal text without float noise: 22.0 -> "22", 22.5 -> "22.5"."""
    number = Decimal(repr(value)).normalize()
    return f"{number:f}"
