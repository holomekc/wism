"""Read-only on/off parameters; writable ones too in read-only mode."""

from __future__ import annotations

from datetime import UTC, datetime
from typing import TYPE_CHECKING, Any

from homeassistant.components.binary_sensor import (
    BinarySensorDeviceClass,
    BinarySensorEntity,
)
from homeassistant.const import EntityCategory, Platform
from homeassistant.helpers.device_registry import DeviceInfo
from homeassistant.util import slugify

from .const import DOMAIN
from .entity import WismEntity, gateway_identifier, on_off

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
    """Add the gateway's connectivity and the binary sensors of all detected devices."""
    async_add_entities(
        [
            WismConnectivitySensor(entry),
            *(
                WismBinarySensor(entry, device, description)
                for device, description in entry.runtime_data.entities(
                    Platform.BINARY_SENSOR
                )
            ),
        ]
    )


class WismBinarySensor(WismEntity, BinarySensorEntity):
    """A WOLF on/off parameter shown as a binary sensor."""

    _platform = Platform.BINARY_SENSOR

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
        return on_off(self._state)


class WismConnectivitySensor(BinarySensorEntity):
    """Whether the gateway serves values; if not, why and when the library tries again.

    Always available, so automations can watch it (an outage is `off`, not `unavailable`).
    Named by its device class.
    """

    _attr_has_entity_name = True
    _attr_should_poll = False
    _attr_device_class = BinarySensorDeviceClass.CONNECTIVITY
    _attr_entity_category = EntityCategory.DIAGNOSTIC

    def __init__(self, entry: WismConfigEntry) -> None:
        """Initialize."""
        self._hub = entry.runtime_data.hub
        identifier = gateway_identifier(entry)
        self._attr_unique_id = f"{identifier}_connectivity"
        self._attr_device_info = DeviceInfo(identifiers={(DOMAIN, identifier)})
        # English in every language, as the other entity ids.
        self.entity_id = f"{Platform.BINARY_SENSOR}.{slugify(entry.title)}_connectivity"

    @property
    def is_on(self) -> bool:
        """Connected and serving."""
        return self._hub.online

    @property
    def extra_state_attributes(self) -> dict[str, Any] | None:
        """Why the last attempt failed and when the next one follows."""
        connection = self._hub.connection
        if self._hub.online or connection.reason is None:
            return None
        next_attempt = (
            None
            if connection.next_attempt is None
            else datetime.fromtimestamp(connection.next_attempt, UTC).isoformat()
        )
        return {
            "reason": connection.reason,
            "error": connection.error,
            "next_attempt": next_attempt,
        }

    async def async_added_to_hass(self) -> None:
        """Follow the connection."""
        self.async_on_remove(
            self._hub.async_add_connection_listener(self.async_write_ha_state)
        )
