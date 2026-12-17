"""Constants of the WOLF ISM7 (local) integration."""

from __future__ import annotations

from datetime import timedelta
from typing import Final

from homeassistant.const import Platform

DOMAIN: Final = "wism"
MANUFACTURER: Final = "WOLF"

DEFAULT_PORT: Final = 9092
# Connect, logon and system configuration; enforced by the library.
CONNECT_TIMEOUT: Final = 30.0
# How long `Gateway.close()` waits; if the gateway is slower, the library finishes the
# close in the background.
CLOSE_TIMEOUT: Final = 10.0

# How long the gateway may be offline before a repair issue says so.
OFFLINE_ISSUE_DELAY: Final = timedelta(minutes=30)

# Removed option (names follow Home Assistant's language); dropped by the migration to 1.2.
CONF_LANGUAGE: Final = "language"
CONF_EXPERT: Final = "expert"
CONF_READ_ONLY: Final = "read_only"
# Every identity the gateway was recognized by (entry data); the unique id never changes.
CONF_IDENTITIES: Final = "identities"
# How often the gateway samples the values of each class, in seconds.
CONF_FAST_SAMPLING: Final = "fast_sampling"
CONF_MEASURED_SAMPLING: Final = "measured_sampling"
CONF_SLOW_SAMPLING: Final = "slow_sampling"
# Class of single values: {"device/parameter id": "fast" | "measured" | "slow"}.
CONF_SAMPLING_OVERRIDES: Final = "sampling_overrides"

DEFAULT_EXPERT: Final = False
DEFAULT_READ_ONLY: Final = False
DEFAULT_FAST_SAMPLING: Final = 60
DEFAULT_MEASURED_SAMPLING: Final = 60
DEFAULT_SLOW_SAMPLING: Final = 300
# The library refuses shorter intervals.
MIN_SAMPLING: Final = 10
MAX_SAMPLING: Final = 3600
SAMPLING_CLASSES: Final = ("fast", "measured", "slow")
# The catalog's own language: loading it with this one keeps no translations. Names come
# from the translation files; the catalog's texts are only the fallback for names without a
# translation key, which read the same in every language.
CATALOG_LANGUAGE: Final = "de"
# Entity ids are made from the English names, whatever Home Assistant's language.
ENTITY_ID_LANGUAGE: Final = "en"

PLATFORMS: Final = [
    Platform.BINARY_SENSOR,
    Platform.NUMBER,
    Platform.SELECT,
    Platform.SENSOR,
    Platform.SWITCH,
]
