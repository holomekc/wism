"""The only module that touches the `wism` library.

Everything WOLF-specific (protocol, detection, conversion, write validation, reconnects and
backoff) is decided in the library; the integration only maps its results onto Home
Assistant. The library is typed (`wism/_core.pyi`), so the integration is type-checked
against it.

What the integration relies on:

- `Gateway.connect` opens TCP + TLS (certificate built into the package), logs on and reads
  the system configuration, bounded by `timeout`. One session per gateway and process: a
  connect while an earlier session is still closing raises `GatewayUnreachable`.
- After `start`, the library supervises the session (reconnects, backoff, no write replay).
  `online` is False until the first complete read. `changes()` can be called once; the
  stream yields the first read as one batch, a batch whenever states change, and a
  (possibly empty) batch whenever `online` flips. It ends after `close()` and raises
  `LogonRefused` (password changed) or `GatewayError` (a different gateway answers) when
  supervision gives up, and `InstallationChanged` when a reconnect detected other devices or
  parameters (detect again).
- `info.identity` is the preferred id of the gateway (serial number, else MAC address);
  `info.identities` holds every id it can be recognized by. A firmware update that adds a
  serial number changes `identity`, so entries match any of `identities`.
- `connection` tells whether a session serves values and, if not, why the last attempt
  failed (`reason`, `error`) and when the next one follows (`next_attempt`, epoch seconds).
  An attempt that fails yields an (empty) batch too.
- `write` validates before sending (`CommandError`), writes and returns the state read back.
- `close(timeout=…)` is idempotent, removes subscriptions and closes TLS cleanly.
- Errors carry `retry_after` (seconds), the library's backoff for the next attempt.
"""

from __future__ import annotations

import asyncio
from functools import partial
from typing import TYPE_CHECKING, Final

from homeassistant.core import callback
from homeassistant.util.hass_dict import HassKey
import wism
from wism import (
    Catalog,
    CatalogError,
    Change,
    CommandError,
    Connection,
    Device,
    Entity,
    Gateway,
    GatewayError,
    GatewayInfo,
    GatewayUnreachable,
    Installation,
    InstallationChanged,
    LogonRefused,
    TlsError,
    WismError,
)

from .const import CATALOG_LANGUAGE

if TYPE_CHECKING:
    from homeassistant.core import HomeAssistant

__all__ = [
    "REASON_BUSY",
    "REASON_INVALID_CREDENTIALS",
    "Catalog",
    "CatalogError",
    "Change",
    "CommandError",
    "Connection",
    "Device",
    "Entity",
    "Gateway",
    "GatewayError",
    "GatewayInfo",
    "GatewayUnreachable",
    "Installation",
    "InstallationChanged",
    "LogonRefused",
    "State",
    "TlsError",
    "WismError",
    "async_connect",
    "async_get_catalog",
    "async_release_catalog",
]

# `LogonRefused.reason` values the integration distinguishes; others count as "cannot connect".
REASON_INVALID_CREDENTIALS: Final = "invalid_credentials"
# Another client (not this process) is connected to the gateway.
REASON_BUSY: Final = "busy"

# Numbers are exact decimals, on/off values bool, option lists the option key, dates, times
# and programs ISO text; None: no value.
type State = wism.State | None

# The built-in catalog, without translations (names come from the translation files).
_CATALOG: HassKey[Catalog] = HassKey("wism_catalog")
_CATALOG_LOCK: HassKey[asyncio.Lock] = HassKey("wism_catalog_lock")


async def async_get_catalog(hass: HomeAssistant) -> Catalog:
    """The built-in catalog, in its own language only: no translations are loaded.

    Loaded once per Home Assistant instance. Loading is blocking and takes a moment, so it
    runs in the executor, and entries set up at the same time wait for one load. Raises
    `CatalogError`.
    """
    if (catalog := hass.data.get(_CATALOG)) is not None:
        return catalog
    lock = hass.data.setdefault(_CATALOG_LOCK, asyncio.Lock())
    async with lock:
        if (catalog := hass.data.get(_CATALOG)) is None:
            catalog = await hass.async_add_executor_job(
                partial(Catalog.default, languages=[CATALOG_LANGUAGE])
            )
            hass.data[_CATALOG] = catalog
    return catalog


@callback
def async_release_catalog(hass: HomeAssistant) -> None:
    """Forget the catalog, so its memory is freed once no entry uses it."""
    hass.data.pop(_CATALOG, None)


async def async_connect(host: str, port: int, password: str, timeout: float) -> Gateway:
    """Connect and log on; raises the library's errors."""
    return await Gateway.connect(host, password, port=port, timeout=timeout)
