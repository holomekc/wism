"""Writable numeric parameters."""

from __future__ import annotations

from decimal import Decimal
from typing import TYPE_CHECKING

from homeassistant.components.number import NumberEntity, NumberMode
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
    """A writable WOLF number; range and step come from the WOLF data.

    No device class: with one, Home Assistant converts values to the user's unit system
    (70 °F would be written as 21.11 °C), and the gateway refuses values off the step.
    """

    _platform = Platform.NUMBER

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

    @property
    def native_value(self) -> float | None:
        """Current value."""
        state = self._state
        if isinstance(state, Decimal | int):
            return float(state)
        return None

    async def async_set_native_value(self, value: float) -> None:
        """Write; the library validates range and step before sending."""
        await self._async_write(format_number(value, self._description.step))


# Digits kept past the step's decimals; float noise sits around the 15th significant digit.
_NOISE_DIGITS = 6


def format_number(value: float, step: float | None) -> str:
    """Plain decimal text without float noise: 22.0 -> "22", 22.5 -> "22.5".

    Arithmetic in automations leaves noise (1.1 * 50 = 55.00000000000001) that the library
    would refuse as off the step. Rounding to a few digits past the step's decimals removes
    the noise only: 55.5 on a step of 1 stays 55.5, and the library refuses it.
    """
    number = Decimal(repr(value))
    if step is not None:
        exponent = Decimal(repr(step)).normalize().as_tuple().exponent
        if isinstance(exponent, int):
            number = number.quantize(
                Decimal(1).scaleb(min(exponent, 0) - _NOISE_DIGITS)
            )
    return f"{number.normalize():f}"
