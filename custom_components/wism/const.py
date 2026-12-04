"""Constants of the WOLF ISM7 (local) integration."""

from __future__ import annotations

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
FALLBACK_LANGUAGE: Final = "en"
# Language option: follow Home Assistant's language (the default).
LANGUAGE_HOME_ASSISTANT: Final = "home_assistant"

PLATFORMS: Final = [
    Platform.BINARY_SENSOR,
    Platform.NUMBER,
    Platform.SELECT,
    Platform.SENSOR,
    Platform.SWITCH,
]
