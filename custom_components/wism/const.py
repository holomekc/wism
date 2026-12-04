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

DEFAULT_EXPERT: Final = False
DEFAULT_READ_ONLY: Final = False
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
