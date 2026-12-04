"""Read-only numbers, option lists and texts; writable ones too in read-only mode."""

from __future__ import annotations

from datetime import date
from typing import TYPE_CHECKING

from homeassistant.components.sensor import (
    SensorDeviceClass,
    SensorEntity,
    SensorStateClass,
)
from homeassistant.const import Platform

from .entity import WismEntity, option_key, state_keys

if TYPE_CHECKING:
    from decimal import Decimal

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
    """Add the sensors of all detected devices."""
    async_add_entities(
        WismSensor(entry, device, description)
        for device, description in entry.runtime_data.entities(Platform.SENSOR)
    )


class WismSensor(WismEntity, SensorEntity):
    """A WOLF parameter shown as a sensor; option lists show their state key."""

    _allow_config_category = False
    _platform = Platform.SENSOR

    def __init__(
        self, entry: WismConfigEntry, device: Device, description: WolfEntity
    ) -> None:
        """Initialize."""
        super().__init__(entry, device, description)
        self._states = state_keys(description)
        if description.options is not None:
            self._attr_device_class = SensorDeviceClass.ENUM
            self._attr_options = list(self._states.values())
            return
        self._attr_native_unit_of_measurement = description.unit
        device_class = _enum_or_none(SensorDeviceClass, description.device_class)
        # An enum sensor without options would be rejected by Home Assistant.
        if device_class is not SensorDeviceClass.ENUM:
            self._attr_device_class = device_class
        # Writable parameters shown read-only are settings, not measurements: no
        # long-term statistics for them.
        if description.platform == Platform.SENSOR:
            self._attr_state_class = _enum_or_none(
                SensorStateClass, description.state_class
            )
        self._attr_suggested_display_precision = description.display_precision

    @property
    def native_value(self) -> Decimal | int | str | date | None:
        """The state in the form the device class expects."""
        state = self._state
        if self._description.options is not None:
            key = option_key(state)
            return None if key is None else self._states.get(key)
        if isinstance(state, bool):
            return int(state)
        if self.device_class is SensorDeviceClass.DATE and isinstance(state, str):
            try:
                return date.fromisoformat(state)
            except ValueError:
                return None
        return state


def _enum_or_none[E: (SensorDeviceClass, SensorStateClass)](
    kind: type[E], value: str | None
) -> E | None:
    """Home Assistant's value, or None if this Home Assistant does not know it."""
    try:
        return kind(value) if value else None
    except ValueError:
        return None
