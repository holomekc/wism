"""Fixtures of the Home Assistant integration tests.

The tests run the real wism library against `wism.testing.FakeGateway`, which speaks the
gateway protocol in memory: the real session, detection with the built-in catalog,
serving, supervision and write validation. Fake hosts end in `.invalid`, so a test can
never reach a real gateway.

The fake's reference installation: a CGB-2 heat generator (bus address 0x08), a BM-2
control module (0x35) with a hot water system, and a mixer module MM (0x51) with its
mixer circuit (0x85). Values are raw telegram words, set with `FakeGateway.set_value`.
"""

from __future__ import annotations

import asyncio
from collections.abc import Awaitable, Callable, Generator
import time
from typing import Any

from homeassistant.const import CONF_HOST, CONF_PASSWORD, CONF_PORT
from homeassistant.core import HomeAssistant
import pytest
from pytest_homeassistant_custom_component.common import MockConfigEntry
from wism.testing import FakeGateway

from custom_components.wism.const import DOMAIN

HOST = "wism-test.invalid"
PORT = 9092
PASSWORD = "gateway-secret"
# The identity of the fake's default serial number: stable, so entity ids are too.
IDENTITY = "8fbbf5bef6d3e537eba6c7ac"

ENTRY_DATA = {CONF_HOST: HOST, CONF_PORT: PORT, CONF_PASSWORD: PASSWORD}

# (bus address, info number) of the telegrams the tests read and write.
BOILER_WATER_TEMPERATURE = (0x08, 13)  # 0.1 °C
BURNER_STATUS = (0x08, 10068)  # option key
BURNER = (0x08, 370)  # on/off in bit 3
DHW_SET_POINT = (0x35, 19)  # writable, 0.1 °C, 25..65 step 1
DHW_PROGRAM = (0x35, 10101)  # writable option list
DHW_STATUS = (0x35, 10134)  # option list with repeated texts
ONE_TIME_DHW = (0x35, 10117)  # writable on/off
MIXER_FLOW_TEMPERATURE = (0x85, 10119)  # 0.1 °C

_POLL = 0.01

INITIAL_VALUES = {
    BOILER_WATER_TEMPERATURE: 453,
    BURNER_STATUS: 5,
    BURNER: 8,
    DHW_SET_POINT: 500,
    DHW_PROGRAM: 1,
    DHW_STATUS: 6,
    ONE_TIME_DHW: 0,
}


@pytest.fixture(autouse=True)
def auto_enable_custom_integrations(enable_custom_integrations: None) -> None:
    """Load custom_components/wism in every test."""


@pytest.fixture
def fake_gateway() -> Generator[FakeGateway]:
    """The gateway at HOST:PORT, with the reference installation and some values."""
    fake = FakeGateway.reference(password=PASSWORD, host=HOST, port=PORT)
    for (bus_address, infonumber), value in INITIAL_VALUES.items():
        fake.set_value(bus_address, infonumber, value)
    yield fake
    fake.close()


async def until(
    hass: HomeAssistant, condition: Callable[[], object], timeout: float = 5.0
) -> None:
    """Wait until `condition` holds; the library delivers from its own threads.

    Sleeps in a thread, not on the event loop: tests that freeze the clock freeze the
    loop's timers too.
    """
    loop = asyncio.get_running_loop()
    for _ in range(int(timeout / _POLL)):
        await hass.async_block_till_done()
        if condition():
            return
        await loop.run_in_executor(None, time.sleep, _POLL)
    raise AssertionError("condition not reached")


@pytest.fixture
def config_entry() -> MockConfigEntry:
    """A configured gateway."""
    return MockConfigEntry(
        domain=DOMAIN,
        title="WOLF ISM7",
        unique_id=IDENTITY,
        data=dict(ENTRY_DATA),
        minor_version=2,
    )


type SetupIntegration = Callable[..., Awaitable[MockConfigEntry]]


@pytest.fixture
def setup_integration(
    hass: HomeAssistant, config_entry: MockConfigEntry, fake_gateway: FakeGateway
) -> SetupIntegration:
    """Set up the entry, optionally with options, and wait for the first read."""

    async def _setup(**options: Any) -> MockConfigEntry:
        config_entry.add_to_hass(hass)
        if options:
            hass.config_entries.async_update_entry(config_entry, options=options)
        assert await hass.config_entries.async_setup(config_entry.entry_id)
        await until(hass, lambda: config_entry.runtime_data.hub.online)
        return config_entry

    return _setup
