"""A pure-Python stand-in for the `wism` library.

conftest.py installs this module as `sys.modules["wism"]`, so the integration runs without
the Rust extension. It implements the contract in `custom_components/wism/gateway.py`:
exceptions, `Catalog.default()` and `Gateway.connect()` returning a `FakeGateway`.

The fake installation has three devices: a heat generator, a control module and a mixer
circuit behind the control module. Names exist in German and English, like catalog texts.
"""

from __future__ import annotations

import asyncio
from collections.abc import AsyncIterator, Awaitable, Callable, Mapping, Sequence
from dataclasses import dataclass, field
from decimal import Decimal
from typing import Any

__version__ = "0.1.0"

type State = Decimal | int | bool | str | None


class WismError(Exception):
    """Base of all library errors."""

    def __init__(self, *args: object, retry_after: float | None = None) -> None:
        super().__init__(*args)
        self.retry_after = retry_after


class GatewayUnreachable(WismError):
    """TCP connect failed or timed out."""


class LogonRefused(WismError):
    """The gateway refused the logon."""

    def __init__(
        self, reason: str, *args: object, retry_after: float | None = None
    ) -> None:
        super().__init__(reason, *args, retry_after=retry_after)
        self.reason = reason


class TlsError(WismError):
    """TLS handshake failed."""


class CommandError(WismError):
    """A write was refused before anything was sent."""


class GatewayError(WismError):
    """The gateway rejected a request or is offline."""


@dataclass(frozen=True)
class Catalog:
    """Catalog with only the attributes the integration uses."""

    source: str = "WOLF test catalog 1.0"
    languages: Sequence[str] = ("de", "en")

    @staticmethod
    def default() -> Catalog:
        """Return the catalog shipped in the package (blocking in the real library)."""
        return Catalog()


@dataclass(frozen=True)
class GatewayInfo:
    """What the gateway reported at logon."""

    identity: str = "0011223344aa"
    type: str = "ISM7"
    firmware: str | None = "1.2.3"


@dataclass(frozen=True)
class Entity:
    """One WOLF parameter, described for Home Assistant."""

    key: str
    platform: str
    name: str
    unit: str | None = None
    device_class: str | None = None
    state_class: str | None = None
    min: float | None = None
    max: float | None = None
    step: float | None = None
    options: Mapping[int, str] | None = None
    entity_category: str | None = None
    enabled_by_default: bool = True
    display_precision: int | None = None


@dataclass(frozen=True)
class Device:
    """One WOLF device."""

    slug: str
    name: str
    model: str
    sw_version: str | None
    via: str | None
    entities: Sequence[Entity]


@dataclass(frozen=True)
class Installation:
    """Result of detection."""

    devices: Sequence[Device]


@dataclass(frozen=True)
class Change:
    """A new state of one entity."""

    device: str
    key: str
    state: State


_TEXTS: dict[str, dict[str, str]] = {
    "heat_generator": {"de": "Wärmeerzeuger", "en": "Heat generator"},
    "control_module": {"de": "Bedienmodul", "en": "Control module"},
    "mixer_circuit": {"de": "Mischerkreis 1", "en": "Mixer circuit 1"},
    "flow": {"de": "Vorlauftemperatur", "en": "Flow temperature"},
    "status": {"de": "Betriebsstatus", "en": "Operating state"},
    "off": {"de": "Aus", "en": "Off"},
    "heating": {"de": "Heizbetrieb", "en": "Heating"},
    "burner": {"de": "Brenner", "en": "Burner"},
    "starts": {"de": "Brennerstarts", "en": "Burner starts"},
    "maintenance": {"de": "Wartungsdatum", "en": "Maintenance date"},
    "setpoint": {"de": "Raumsolltemperatur", "en": "Room set point"},
    "program": {"de": "Programmwahl", "en": "Program"},
    "standby": {"de": "Standby", "en": "Standby"},
    "auto": {"de": "Automatik", "en": "Automatic"},
    "eco": {"de": "Sparbetrieb", "en": "Eco mode"},
    "mixer_flow": {"de": "Mischerkreistemperatur", "en": "Mixer temperature"},
    "hysteresis": {"de": "Hysterese", "en": "Hysteresis"},
}


def build_installation(language: str = "en", expert: bool = False) -> Installation:
    """Build the fake installation in one language."""

    def t(text: str) -> str:
        return _TEXTS[text][language]

    heat_generator = [
        Entity(
            "3101",
            "sensor",
            t("flow"),
            unit="°C",
            device_class="temperature",
            state_class="measurement",
            display_precision=1,
        ),
        Entity(
            "3200",
            "sensor",
            t("status"),
            device_class="enum",
            options={0: t("off"), 1: t("heating")},
        ),
        Entity("3300", "binary_sensor", t("burner"), device_class="running"),
        Entity("3500", "sensor", t("maintenance"), device_class="date"),
    ]
    if expert:
        heat_generator.append(
            Entity(
                "3400",
                "sensor",
                t("starts"),
                state_class="total_increasing",
                entity_category="diagnostic",
                enabled_by_default=False,
            )
        )
    control_module = [
        Entity(
            "5112",
            "number",
            t("setpoint"),
            unit="°C",
            device_class="temperature",
            min=5.0,
            max=30.0,
            step=0.5,
            entity_category="config",
        ),
        Entity(
            "5113",
            "select",
            t("program"),
            options={0: t("standby"), 1: t("auto"), 2: t("heating")},
        ),
        Entity("5114", "switch", t("eco")),
    ]
    if expert:
        control_module.append(
            Entity(
                "5115",
                "number",
                t("hysteresis"),
                unit="°C",
                min=1.0,
                max=10.0,
                step=1.0,
                entity_category="config",
                enabled_by_default=False,
            )
        )
    mixer = [
        Entity(
            "6101",
            "sensor",
            t("mixer_flow"),
            unit="°C",
            device_class="temperature",
            state_class="measurement",
        )
    ]
    return Installation(
        devices=[
            Device(
                "cgb_2_0", t("heat_generator"), "CGB-2", "2.10", None, heat_generator
            ),
            Device("bm_2_0", t("control_module"), "BM-2", "1.40", None, control_module),
            Device("mk_bm_2_1", t("mixer_circuit"), "BM-2", None, "bm_2_0", mixer),
        ]
    )


INITIAL_STATES: list[Change] = [
    Change("cgb_2_0", "3101", Decimal("45.3")),
    Change("cgb_2_0", "3200", 1),
    Change("cgb_2_0", "3300", True),
    Change("cgb_2_0", "3500", "2026-11-02"),
    Change("bm_2_0", "5112", Decimal("21.5")),
    Change("bm_2_0", "5113", 1),
    Change("bm_2_0", "5114", False),
    Change("mk_bm_2_1", "6101", None),
]


@dataclass
class FakeGateway:
    """Fake of a connected gateway session."""

    host: str
    password: str
    port: int
    info: GatewayInfo = field(default_factory=GatewayInfo)
    online: bool = True
    detect_calls: list[dict[str, Any]] = field(default_factory=list)
    start_calls: list[dict[str, Any]] = field(default_factory=list)
    writes: list[dict[str, str]] = field(default_factory=list)
    close_count: int = 0
    detect_error: BaseException | None = None
    # Called for every write; returns the read-back state or raises.
    write_handler: Callable[[str, str, str], Awaitable[State]] | None = None
    _queue: asyncio.Queue[Sequence[Change] | BaseException | None] = field(
        default_factory=asyncio.Queue
    )
    _consumers: int = 0

    async def detect(
        self, catalog: Catalog, *, language: str, expert: bool
    ) -> Installation:
        """Detect the installation."""
        self.detect_calls.append(
            {"catalog": catalog, "language": language, "expert": expert}
        )
        if self.detect_error is not None:
            raise self.detect_error
        return build_installation(language, expert)

    async def start(self, installation: Installation, *, poll_interval: float) -> None:
        """Start serving: the first read arrives as the first batch of changes."""
        self.start_calls.append(
            {"installation": installation, "poll_interval": poll_interval}
        )
        self._queue.put_nowait(list(INITIAL_STATES))

    async def changes(self) -> AsyncIterator[Sequence[Change]]:
        """Yield batches of changes until closed."""
        self._consumers += 1
        while True:
            item = await self._queue.get()
            if item is None:
                return
            if isinstance(item, BaseException):
                raise item
            yield item

    async def write(self, *, device: str, key: str, payload: str) -> State:
        """Write one value and return the state read back."""
        self.writes.append({"device": device, "key": key, "payload": payload})
        if self.write_handler is not None:
            return await self.write_handler(device, key, payload)
        return payload

    async def close(self) -> None:
        """Close the session; ends `changes()`."""
        self.close_count += 1
        self.online = False
        self._queue.put_nowait(None)

    # Test helpers, not part of the contract.

    def push(self, *changes: Change) -> None:
        """Push a batch of changes."""
        self._queue.put_nowait(list(changes))

    def set_online(self, online: bool) -> None:
        """Flip `online`; the library then yields a (possibly empty) batch."""
        self.online = online
        self._queue.put_nowait([])

    def fail(self, error: BaseException) -> None:
        """Make `changes()` raise."""
        self._queue.put_nowait(error)


class Gateway:
    """Entry point of the library: `await Gateway.connect(...)`."""

    # Replaced per test by the `wism_connect` fixture.
    connect_handler: Callable[..., Awaitable[FakeGateway]]

    @staticmethod
    async def connect(
        host: str, password: str, *, port: int = 9092, timeout: float = 30.0
    ) -> FakeGateway:
        """Connect, log on and read the system configuration."""
        return await Gateway.connect_handler(host, password, port=port, timeout=timeout)
