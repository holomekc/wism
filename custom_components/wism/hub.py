"""Push hub: consumes the library's changes and notifies only the entities concerned."""

from __future__ import annotations

from collections import deque
from dataclasses import dataclass
import logging
from typing import TYPE_CHECKING, Final

from homeassistant.config_entries import ConfigEntry
from homeassistant.const import Platform
from homeassistant.core import CALLBACK_TYPE, HomeAssistant, callback
from homeassistant.exceptions import HomeAssistantError
from homeassistant.helpers.event import async_call_later

from .const import DOMAIN, OFFLINE_ISSUE_DELAY
from .gateway import (
    REASON_INVALID_CREDENTIALS,
    CommandError,
    GatewayError,
    InstallationChanged,
    LogonRefused,
    WismError,
)
from .helpers import (
    async_close_quietly,
    async_create_gateway_offline_issue,
    async_create_wrong_gateway_issue,
    async_delete_gateway_offline_issue,
)

if TYPE_CHECKING:
    from collections.abc import Iterator, Sequence
    from datetime import datetime

    from .gateway import (
        Catalog,
        Change,
        Connection,
        Device,
        Entity,
        Gateway,
        Installation,
        State,
    )

_LOGGER = logging.getLogger(__name__)

# Least delay before reloading an entry whose session the library gave up on.
MIN_RELOAD_DELAY: Final = 60.0
# Refused writes kept for diagnostics.
REFUSED_WRITES_KEPT: Final = 20

# Platforms used instead of the writable ones in read-only mode.
_READ_ONLY_PLATFORM: Final = {
    Platform.NUMBER: Platform.SENSOR,
    Platform.SELECT: Platform.SENSOR,
    Platform.SWITCH: Platform.BINARY_SENSOR,
}

type EntityKey = tuple[str, str]


@dataclass(slots=True)
class WismRuntime:
    """What a loaded entry holds (`entry.runtime_data`)."""

    gateway: Gateway
    catalog: Catalog
    installation: Installation
    hub: WismHub
    # English entity and device names by translation key (`component.wism.…`): entity ids
    # are made from them, whatever Home Assistant's language.
    english: dict[str, str]
    read_only: bool

    def entities(self, platform: Platform) -> Iterator[tuple[Device, Entity]]:
        """The entities served by one platform, honouring read-only mode."""
        for device in self.installation.devices:
            for entity in device.entities:
                if self.platform_of(entity) is platform:
                    yield device, entity

    def platform_of(self, entity: Entity) -> Platform | None:
        """The platform that serves an entity, or None if unknown to this version."""
        try:
            platform = Platform(entity.platform)
        except ValueError:
            return None
        if self.read_only:
            platform = _READ_ONLY_PLATFORM.get(platform, platform)
        return platform


type WismConfigEntry = ConfigEntry[WismRuntime]


class WismHub:
    """Holds the current states and calls per-entity listeners on push."""

    def __init__(
        self, hass: HomeAssistant, entry: WismConfigEntry, gateway: Gateway
    ) -> None:
        """Initialize."""
        self._hass = hass
        self._entry = entry
        self._gateway = gateway
        self._states: dict[EntityKey, State] = {}
        self._listeners: dict[EntityKey, list[CALLBACK_TYPE]] = {}
        # Called when the connection changes (the gateway's own entities).
        self._connection_listeners: list[CALLBACK_TYPE] = []
        self._closing = False
        # False until the library has read all values once.
        self.online = gateway.online
        self.connection: Connection = gateway.connection
        # Cancels the pending repair issue of an outage.
        self._cancel_offline_issue: CALLBACK_TYPE | None = None
        self._offline_issue = False
        # Whether the gateway went offline after serving (logged once, see _set_online).
        self._lost = False
        self.refused_writes: deque[dict[str, str]] = deque(maxlen=REFUSED_WRITES_KEPT)

    def state(self, device: str, key: str) -> State:
        """The last known state, None if unknown."""
        return self._states.get((device, key))

    def states(self, device: str) -> dict[str, State]:
        """All known states of one device (diagnostics)."""
        return {
            key: value for (dev, key), value in self._states.items() if dev == device
        }

    @callback
    def async_add_listener(
        self, device: str, key: str, update: CALLBACK_TYPE
    ) -> CALLBACK_TYPE:
        """Call `update` when the entity's state or availability changes."""
        listeners = self._listeners.setdefault((device, key), [])
        listeners.append(update)

        @callback
        def remove() -> None:
            listeners.remove(update)
            if not listeners:
                del self._listeners[(device, key)]

        return remove

    @callback
    def async_add_connection_listener(self, update: CALLBACK_TYPE) -> CALLBACK_TYPE:
        """Call `update` when the connection changes."""
        self._connection_listeners.append(update)

        @callback
        def remove() -> None:
            self._connection_listeners.remove(update)

        return remove

    async def async_run(self) -> None:
        """Consume the library's changes until the session ends."""
        try:
            async for batch in self._gateway.changes():
                self._apply(batch)
        except LogonRefused as err:
            self._set_online(False)
            if err.reason == REASON_INVALID_CREDENTIALS:
                _LOGGER.warning("Gateway refused the password, reauthentication needed")
                # Supervision gave up; close, so the reauth flow gets the gateway.
                await async_close_quietly(self._gateway)
                self._entry.async_start_reauth(self._hass)
            else:
                self._async_restart(err)
        except InstallationChanged as err:
            # A reconnect found other devices: start over at once, so a module that went
            # missing does not keep showing its last values and new ones show up. Not a
            # failure, and not a loop: the reload detects what the reconnect found.
            self._set_online(False)
            _LOGGER.info("%s: %s, reloading", self._entry.title, err)
            if not self._closing:
                self._hass.config_entries.async_schedule_reload(self._entry.entry_id)
        except GatewayError as err:
            # A different gateway answers at the address (or it no longer says which one
            # it is). Reloading would find the same gateway again; the user reconfigures.
            self._set_online(False)
            _LOGGER.error("Stopped serving %s: %s", self._entry.title, err)
            async_create_wrong_gateway_issue(self._hass, self._entry)
            await async_close_quietly(self._gateway)
        except WismError as err:
            self._set_online(False)
            self._async_restart(err)
        except Exception as err:
            _LOGGER.exception("Unexpected error in the gateway session")
            self._set_online(False)
            self._async_restart(err)
        else:
            self._set_online(False)
            # The stream ends after `close()`; if nobody closed it, start over.
            self._async_restart(None)

    @callback
    def async_closing(self) -> None:
        """The entry closes the session: an ending session is expected now."""
        self._closing = True
        self._cancel_offline_timer()

    async def async_write(self, device: str, key: str, payload: str) -> None:
        """Write a value and show the state read back."""
        try:
            state = await self._gateway.write(device=device, key=key, payload=payload)
        except CommandError as err:
            self.refused_writes.append(
                {"device": device, "key": key, "payload": payload, "error": str(err)}
            )
            raise HomeAssistantError(
                translation_domain=DOMAIN,
                translation_key="command_rejected",
                translation_placeholders={"error": str(err)},
            ) from err
        except WismError as err:
            raise HomeAssistantError(
                translation_domain=DOMAIN,
                translation_key="write_failed",
                translation_placeholders={"error": str(err)},
            ) from err
        self._set_state(device, key, state)

    @callback
    def _apply(self, batch: Sequence[Change]) -> None:
        for change in batch:
            self._set_state(change.device, change.key, change.state)
        self._set_connection(self._gateway.connection)

    @callback
    def _set_connection(self, connection: Connection) -> None:
        details = _details(connection) != _details(self.connection)
        self.connection = connection
        if connection.online != self.online:
            self._set_online(connection.online)
        elif details:
            if self._offline_issue:
                self._raise_offline_issue()
            for update in list(self._connection_listeners):
                _call(update)

    @callback
    def _set_state(self, device: str, key: str, state: State) -> None:
        self._states[(device, key)] = state
        for update in list(self._listeners.get((device, key), ())):
            _call(update)

    @callback
    def _set_online(self, online: bool) -> None:
        if online == self.online:
            return
        self.online = online
        if not online and not self._closing:
            self._lost = True
            _LOGGER.info("Gateway %s is unavailable", self._entry.title)
            self._cancel_offline_timer()
            self._cancel_offline_issue = async_call_later(
                self._hass, OFFLINE_ISSUE_DELAY, self._offline_for_long
            )
        elif online:
            if self._lost:
                self._lost = False
                _LOGGER.info("Gateway %s is available again", self._entry.title)
            self._cancel_offline_timer()
            if self._offline_issue:
                self._offline_issue = False
                async_delete_gateway_offline_issue(self._hass, self._entry)
        for listeners in [*self._listeners.values(), self._connection_listeners]:
            for update in list(listeners):
                _call(update)

    @callback
    def _offline_for_long(self, _: datetime) -> None:
        self._cancel_offline_issue = None
        if not self.online and not self._closing:
            self._offline_issue = True
            self._raise_offline_issue()

    @callback
    def _raise_offline_issue(self) -> None:
        error = self.connection.error or "the session ended"
        async_create_gateway_offline_issue(self._hass, self._entry, error)

    @callback
    def _cancel_offline_timer(self) -> None:
        if self._cancel_offline_issue is not None:
            self._cancel_offline_issue()
            self._cancel_offline_issue = None

    @callback
    def _async_restart(self, err: BaseException | None) -> None:
        """Reload the entry after the library's backoff, never in a tight loop.

        Every reload is a full logon and detection on a gateway that may lock up
        when it is hammered.
        """
        if self._closing:
            return
        backoff = err.retry_after if isinstance(err, WismError) else None
        delay = max(backoff or 0.0, MIN_RELOAD_DELAY)
        _LOGGER.warning(
            "Gateway session ended (%s), reloading in %.0f s",
            err or "the change stream ended",
            delay,
        )

        @callback
        def _reload(_: datetime) -> None:
            if not self._closing:
                self._hass.config_entries.async_schedule_reload(self._entry.entry_id)

        self._entry.async_on_unload(async_call_later(self._hass, delay, _reload))


def _details(connection: Connection) -> tuple[str | None, str | None, float | None]:
    return connection.reason, connection.error, connection.next_attempt


@callback
def _call(update: CALLBACK_TYPE) -> None:
    """Call one listener; a failing entity must not stop the change stream."""
    try:
        update()
    except Exception:
        entity = getattr(getattr(update, "__self__", None), "entity_id", update)
        _LOGGER.exception("Updating %s failed", entity)
