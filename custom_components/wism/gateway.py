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

if TYPE_CHECKING:
    from collections.abc import Iterable, Sequence

    from homeassistant.core import HomeAssistant

__all__ = [
    "REASON_BUSY",
    "REASON_INVALID_CREDENTIALS",
    "Catalog",
    "CatalogError",
    "Change",
    "CommandError",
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
    "async_release_catalogs",
]

# `LogonRefused.reason` values the integration distinguishes; others count as "cannot connect".
REASON_INVALID_CREDENTIALS: Final = "invalid_credentials"
# Another client (not this process) is connected to the gateway.
REASON_BUSY: Final = "busy"

# Numbers are exact decimals, on/off values bool, option lists the option key, dates, times
# and programs ISO text; None: no value.
type State = wism.State | None

# The built-in catalog by the language it holds the texts of.
_CATALOGS: HassKey[dict[str, Catalog]] = HassKey("wism_catalogs")
_CATALOG_LOCK: HassKey[asyncio.Lock] = HassKey("wism_catalog_lock")


async def async_get_catalog(hass: HomeAssistant, languages: Sequence[str]) -> Catalog:
    """The built-in catalog with the texts of the first of `languages` it has.

    Loaded once per language and Home Assistant instance. Loading is blocking and takes a
    moment, so it runs in the executor, and entries set up at the same time wait for one
    load. Raises `CatalogError`.
    """
    catalogs = hass.data.setdefault(_CATALOGS, {})
    if (catalog := _cached(catalogs, languages)) is not None:
        return catalog
    lock = hass.data.setdefault(_CATALOG_LOCK, asyncio.Lock())
    async with lock:
        if (catalog := _cached(catalogs, languages)) is None:
            catalog = await hass.async_add_executor_job(
                partial(Catalog.default, languages=languages)
            )
            catalogs[_selected(languages, catalog)] = catalog
    return catalog


@callback
def async_release_catalogs(hass: HomeAssistant, in_use: Iterable[Catalog]) -> None:
    """Forget the catalogs that are not `in_use`, so their memory is freed."""
    kept = list(in_use)
    catalogs = hass.data.get(_CATALOGS, {})
    for language, catalog in list(catalogs.items()):
        if not any(catalog is used for used in kept):
            del catalogs[language]


def _selected(languages: Sequence[str], catalog: Catalog) -> str:
    """The language a catalog is loaded with for `languages` (every catalog lists all)."""
    return next((lang for lang in languages if lang in catalog.languages), "de")


def _cached(catalogs: dict[str, Catalog], languages: Sequence[str]) -> Catalog | None:
    any_catalog = next(iter(catalogs.values()), None)
    if any_catalog is None:
        return None
    return catalogs.get(_selected(languages, any_catalog))


async def async_connect(host: str, port: int, password: str, timeout: float) -> Gateway:
    """Connect and log on; raises the library's errors."""
    return await Gateway.connect(host, password, port=port, timeout=timeout)
