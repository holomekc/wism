"""Constants of the WOLF ISM7 (local) integration."""

from __future__ import annotations

from typing import Final

from homeassistant.const import Platform

DOMAIN: Final = "wism"
MANUFACTURER: Final = "WOLF"

DEFAULT_PORT: Final = 9092
# Connect, logon and system configuration; enforced by the library.
CONNECT_TIMEOUT: Final = 30.0
# Upper bound for `Gateway.close()`; the library bounds it as well.
CLOSE_TIMEOUT: Final = 15.0

CONF_LANGUAGE: Final = "language"
CONF_POLL_INTERVAL: Final = "poll_interval"
CONF_EXPERT: Final = "expert"
CONF_READ_ONLY: Final = "read_only"

DEFAULT_POLL_INTERVAL: Final = 60
MIN_POLL_INTERVAL: Final = 10
MAX_POLL_INTERVAL: Final = 3600
DEFAULT_EXPERT: Final = False
DEFAULT_READ_ONLY: Final = False
FALLBACK_LANGUAGE: Final = "en"

PLATFORMS: Final = [
    Platform.BINARY_SENSOR,
    Platform.NUMBER,
    Platform.SELECT,
    Platform.SENSOR,
    Platform.SWITCH,
]
