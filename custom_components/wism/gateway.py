"""The only module that touches the `wism` library.

The Protocols below are the contract between this integration and the library. Everything
WOLF-specific (protocol, detection, conversion, write validation, reconnects and backoff)
is decided in the library; the integration only maps its results onto Home Assistant.

Contract notes:

- `Gateway.connect` opens TCP + TLS (certificate shipped in the package), logs on and reads
  the system configuration, bounded by `timeout`. It honours a process-wide guard per host.
- After `start`, the library supervises the session (reconnects, backoff, no write replay).
  `changes()` is consumed once. It yields a batch whenever states change and also, possibly
  empty, whenever `online` flips. The first read arrives as the first batch. It returns
  after `close()` and raises `LogonRefused` / `WismError` when supervision gives up.
- `write` validates before sending (`CommandError`), writes and returns the state read back.
- `close` is idempotent, removes subscriptions and closes TLS cleanly, bounded by itself.
- Errors may carry `retry_after` (seconds), the library's backoff for the next attempt.
"""

from __future__ import annotations

from decimal import Decimal
from typing import TYPE_CHECKING, Final, Protocol, cast

from homeassistant.util.hass_dict import HassKey

import wism
from wism import (
    CommandError,
    GatewayError,
    GatewayUnreachable,
    LogonRefused,
    TlsError,
    WismError,
)

if TYPE_CHECKING:
    from collections.abc import AsyncIterator, Mapping, Sequence

    from homeassistant.core import HomeAssistant

__all__ = [
    "REASON_BUSY",
    "REASON_INVALID_CREDENTIALS",
    "Catalog",
    "Change",
    "CommandError",
    "Device",
    "Entity",
    "Gateway",
    "GatewayError",
    "GatewayInfo",
    "GatewayUnreachable",
    "Installation",
    "LogonRefused",
    "State",
    "TlsError",
    "WismError",
    "async_connect",
    "async_get_catalog",
    "retry_after",
]

# `LogonRefused.reason` values the integration distinguishes; others count as "cannot connect".
REASON_INVALID_CREDENTIALS: Final = "invalid_credentials"
REASON_BUSY: Final = "busy"

# Numbers are exact decimals, on/off values bool, option lists the option key, dates, times
# and programs ISO text, no value None.
type State = Decimal | int | bool | str | None


class Catalog(Protocol):
    """The WOLF catalog shipped in the package."""

    @property
    def source(self) -> str:
        """Origin of the data, e.g. "WOLF Smartset 4.0.7"."""

    @property
    def languages(self) -> Sequence[str]:
        """Languages of the texts, e.g. ["cs", "de", "en", ...]."""


class GatewayInfo(Protocol):
    """What the gateway reports at logon."""

    @property
    def identity(self) -> str:
        """Stable and unique per gateway, never the IP. Used as config entry unique id."""

    @property
    def type(self) -> str:
        """Gateway type, e.g. "ISM7"."""

    @property
    def firmware(self) -> str | None:
        """Firmware version."""


class Entity(Protocol):
    """One WOLF parameter, described for Home Assistant."""

    @property
    def key(self) -> str:
        """Parameter id, unique within its device and stable across catalog releases."""

    @property
    def platform(self) -> str:
        """`sensor`, `binary_sensor`, `number`, `select` or `switch`."""

    @property
    def name(self) -> str:
        """Translated name."""

    @property
    def unit(self) -> str | None:
        """Unit of measurement."""

    @property
    def device_class(self) -> str | None:
        """Home Assistant device class of the platform; `enum` for option lists."""

    @property
    def state_class(self) -> str | None:
        """Home Assistant state class (sensors only)."""

    @property
    def min(self) -> float | None:
        """Minimum (numbers)."""

    @property
    def max(self) -> float | None:
        """Maximum (numbers)."""

    @property
    def step(self) -> float | None:
        """Step (numbers)."""

    @property
    def options(self) -> Mapping[int, str] | None:
        """Option key to translated text (option lists), in display order."""

    @property
    def entity_category(self) -> str | None:
        """`config`, `diagnostic` or None."""

    @property
    def enabled_by_default(self) -> bool:
        """False for installer (expert) parameters."""

    @property
    def display_precision(self) -> int | None:
        """Decimals to display."""


class Device(Protocol):
    """One detected WOLF device."""

    @property
    def slug(self) -> str:
        """Template and index, e.g. `cgb_2_0`; stable for the installation."""

    @property
    def name(self) -> str:
        """Translated name."""

    @property
    def model(self) -> str:
        """Model, e.g. "CGB-2"."""

    @property
    def sw_version(self) -> str | None:
        """Software version."""

    @property
    def via(self) -> str | None:
        """Slug of the parent device; None means the gateway."""

    @property
    def entities(self) -> Sequence[Entity]:
        """Parameters served for this device."""


class Installation(Protocol):
    """Result of detection."""

    @property
    def devices(self) -> Sequence[Device]:
        """Detected devices, parents before children."""


class Change(Protocol):
    """A new state of one entity."""

    @property
    def device(self) -> str:
        """Device slug."""

    @property
    def key(self) -> str:
        """Entity key."""

    @property
    def state(self) -> State:
        """New state."""


class Gateway(Protocol):
    """A connected gateway session."""

    @property
    def info(self) -> GatewayInfo:
        """What the gateway reported at logon."""

    @property
    def online(self) -> bool:
        """False while the library reconnects."""

    async def detect(
        self, catalog: Catalog, *, language: str, expert: bool
    ) -> Installation:
        """Detect the devices, with texts in `language`; installer parameters if expert."""

    async def start(self, installation: Installation, *, poll_interval: float) -> None:
        """Start serving: first read, push subscriptions, polling."""

    def changes(self) -> AsyncIterator[Sequence[Change]]:
        """Batches of changes; see the module docstring."""

    async def write(self, *, device: str, key: str, payload: str) -> State:
        """Validate, write and return the state read back."""

    async def close(self) -> None:
        """Remove subscriptions and close the session cleanly."""


_CATALOG: HassKey[Catalog] = HassKey("wism_catalog")


async def async_get_catalog(hass: HomeAssistant) -> Catalog:
    """Load the shipped catalog once per process (blocking, so in the executor)."""
    if (catalog := hass.data.get(_CATALOG)) is None:
        catalog = cast(
            "Catalog", await hass.async_add_executor_job(wism.Catalog.default)
        )
        hass.data[_CATALOG] = catalog
    return catalog


async def async_connect(host: str, port: int, password: str, timeout: float) -> Gateway:
    """Connect and log on; raises the library's errors."""
    gateway = await wism.Gateway.connect(host, password, port=port, timeout=timeout)
    return cast("Gateway", gateway)


def retry_after(err: BaseException) -> float | None:
    """The library's backoff hint in seconds, if the error carries one."""
    value = getattr(err, "retry_after", None)
    return float(value) if isinstance(value, int | float) else None
