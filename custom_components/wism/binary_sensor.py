"""Read-only on/off parameters; writable ones too in read-only mode."""

from __future__ import annotations

from typing import TYPE_CHECKING

from homeassistant.components.binary_sensor import BinarySensorEntity
from homeassistant.components.binary_sensor.const import BinarySensorDeviceClass
from homeassistant.const import Platform

from .entity import WismEntity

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
    """Add the binary sensors of all detected devices."""
    async_add_entities(
        WismBinarySensor(entry, device, description)
        for device, description in entry.runtime_data.entities(Platform.BINARY_SENSOR)
    )


class WismBinarySensor(WismEntity, BinarySensorEntity):
    """A WOLF on/off parameter shown as a binary sensor."""

    _allow_config_category = False

    def __init__(
        self, entry: WismConfigEntry, device: Device, description: WolfEntity
    ) -> None:
        """Initialize."""
        super().__init__(entry, device, description)
        try:
            self._attr_device_class = (
                BinarySensorDeviceClass(description.device_class)
                if description.device_class
                else None
            )
        except ValueError:
            self._attr_device_class = None

    @property
    def is_on(self) -> bool | None:
        """On, off or unknown."""
        state = self._state
        return None if state is None else bool(state)
