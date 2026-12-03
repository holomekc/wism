"""Fixtures of the Home Assistant integration tests."""

from __future__ import annotations

from collections.abc import Awaitable, Callable, Generator
import sys
from typing import Any

import pytest

from . import fake_wism

# The integration imports `wism` in exactly one module (gateway.py). Replace the Rust
# library before that module is imported, so the tests need no build.
sys.modules["wism"] = fake_wism

from homeassistant.const import CONF_HOST, CONF_PASSWORD, CONF_PORT  # noqa: E402
from homeassistant.core import HomeAssistant  # noqa: E402
from pytest_homeassistant_custom_component.common import MockConfigEntry  # noqa: E402

from custom_components.wism.const import DOMAIN  # noqa: E402

HOST = "192.0.2.10"
PASSWORD = "gateway-secret"
IDENTITY = fake_wism.GatewayInfo().identity

ENTRY_DATA = {CONF_HOST: HOST, CONF_PORT: 9092, CONF_PASSWORD: PASSWORD}


@pytest.fixture(autouse=True)
def auto_enable_custom_integrations(enable_custom_integrations: None) -> None:
    """Load custom_components/wism in every test."""


class ConnectRecorder:
    """Controls what `wism.Gateway.connect` does and records the calls."""

    def __init__(self) -> None:
        self.calls: list[dict[str, Any]] = []
        self.gateways: list[fake_wism.FakeGateway] = []
        self.error: BaseException | None = None
        self.configure: Callable[[fake_wism.FakeGateway], None] | None = None

    async def __call__(
        self, host: str, password: str, *, port: int, timeout: float
    ) -> fake_wism.FakeGateway:
        self.calls.append(
            {"host": host, "password": password, "port": port, "timeout": timeout}
        )
        if self.error is not None:
            raise self.error
        gateway = fake_wism.FakeGateway(host=host, password=password, port=port)
        if self.configure is not None:
            self.configure(gateway)
        self.gateways.append(gateway)
        return gateway

    @property
    def gateway(self) -> fake_wism.FakeGateway:
        """The last gateway handed out."""
        return self.gateways[-1]


@pytest.fixture
def wism_connect() -> Generator[ConnectRecorder]:
    """Replace `wism.Gateway.connect`."""
    recorder = ConnectRecorder()
    fake_wism.Gateway.connect_handler = recorder
    yield recorder
    del fake_wism.Gateway.connect_handler


@pytest.fixture
def config_entry() -> MockConfigEntry:
    """A configured gateway."""
    return MockConfigEntry(
        domain=DOMAIN,
        title="WOLF ISM7",
        unique_id=IDENTITY,
        data=dict(ENTRY_DATA),
    )


type SetupIntegration = Callable[..., Awaitable[MockConfigEntry]]


@pytest.fixture
def setup_integration(
    hass: HomeAssistant, config_entry: MockConfigEntry, wism_connect: ConnectRecorder
) -> SetupIntegration:
    """Set up the entry, optionally with options, and process the first read."""

    async def _setup(**options: Any) -> MockConfigEntry:
        config_entry.add_to_hass(hass)
        if options:
            hass.config_entries.async_update_entry(config_entry, options=options)
        assert await hass.config_entries.async_setup(config_entry.entry_id)
        await hass.async_block_till_done()
        return config_entry

    return _setup
