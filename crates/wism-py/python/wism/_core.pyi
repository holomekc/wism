"""Type stubs of the Rust extension module."""

from collections.abc import AsyncIterator, Mapping, Sequence
from decimal import Decimal
from os import PathLike
from typing import Self

__version__: str

type State = Decimal | int | bool | str

class WismError(Exception):
    retry_after: float | None
    """wism's reconnect delay in seconds, if the error carries one."""

class CatalogError(WismError): ...
class ConvertError(WismError): ...
class CommandError(WismError):
    """A write that the WOLF data does not allow; nothing was sent."""

class TlsError(WismError): ...
class GatewayUnreachable(WismError): ...

class LogonRefused(WismError):
    reason: str | None
    """`invalid_credentials`, `busy`, `pending`, `error` or what the gateway sent."""

class GatewayError(WismError):
    """The gateway rejected a request, failed, is offline or starting, or the session is
    closed."""

class Catalog:
    @staticmethod
    def from_json(json: str) -> Catalog: ...
    @staticmethod
    def load(path: str | PathLike[str]) -> Catalog:
        """Blocking; run it in an executor."""
    @staticmethod
    def default() -> Catalog:
        """The catalog built into wism. Blocking; run it in an executor."""
    @property
    def source(self) -> str: ...
    @property
    def languages(self) -> list[str]: ...
    def translate(self, german: str, language: str) -> str: ...
    def describe(
        self,
        ptid: int,
        *,
        writable: bool = False,
        expert: bool = False,
        language: str = "de",
    ) -> Parameter | None: ...

class Parameter:
    """A WOLF parameter as an entity would show it, with decoder and write rules."""

    @property
    def platform(self) -> str: ...
    @property
    def name(self) -> str: ...
    @property
    def unit(self) -> str | None: ...
    @property
    def device_class(self) -> str | None: ...
    @property
    def state_class(self) -> str | None: ...
    @property
    def display_precision(self) -> int | None: ...
    @property
    def min(self) -> float | None: ...
    @property
    def max(self) -> float | None: ...
    @property
    def step(self) -> float | None: ...
    @property
    def options(self) -> dict[int, str] | None: ...
    @property
    def entity_category(self) -> str | None: ...
    @property
    def enabled_by_default(self) -> bool: ...
    @property
    def writable(self) -> bool: ...
    @property
    def read_service(self) -> int | None: ...
    @property
    def write_service(self) -> int | None: ...
    @property
    def telegrams(self) -> list[int]: ...
    def decode(self, raw: bytes) -> State | None: ...
    def encode(self, payload: str) -> list[tuple[int, int]]:
        """`(info number, word)` pairs, to write with `write_service`."""

class GatewayInfo:
    @property
    def identity(self) -> str:
        """Stable per gateway and never its address: a hash of its serial number."""
    @property
    def type(self) -> str:
        """E.g. `ISM7` or `Link`."""
    @property
    def firmware(self) -> str | None: ...

class Entity:
    """A WOLF parameter served as a Home Assistant entity."""

    @property
    def key(self) -> str:
        """Parameter id, unique within its device."""
    @property
    def platform(self) -> str:
        """`sensor`, `binary_sensor`, `number`, `select` or `switch`."""
    @property
    def name(self) -> str: ...
    @property
    def unit(self) -> str | None: ...
    @property
    def device_class(self) -> str | None: ...
    @property
    def state_class(self) -> str | None: ...
    @property
    def min(self) -> float | None: ...
    @property
    def max(self) -> float | None: ...
    @property
    def step(self) -> float | None: ...
    @property
    def options(self) -> Mapping[int, str] | None:
        """Option key to translated text, in display order."""
    @property
    def entity_category(self) -> str | None: ...
    @property
    def enabled_by_default(self) -> bool: ...
    @property
    def display_precision(self) -> int | None: ...

class Device:
    @property
    def slug(self) -> str: ...
    @property
    def name(self) -> str: ...
    @property
    def model(self) -> str: ...
    @property
    def sw_version(self) -> str | None: ...
    @property
    def via(self) -> str | None:
        """Slug of the hosting device; `None`: the gateway."""
    @property
    def entities(self) -> Sequence[Entity]: ...

class Installation:
    @property
    def devices(self) -> Sequence[Device]: ...

class Change:
    @property
    def device(self) -> str: ...
    @property
    def key(self) -> str: ...
    @property
    def state(self) -> State | None: ...

class ChangeStream(AsyncIterator[Sequence[Change]]):
    def __aiter__(self) -> Self: ...
    async def __anext__(self) -> Sequence[Change]: ...

class Gateway:
    @staticmethod
    async def connect(
        host: str,
        password: str,
        *,
        port: int = 9092,
        timeout: float = 30.0,
        cert: bytes | None = None,
        cert_password: str | None = None,
    ) -> Gateway:
        """TCP, TLS, logon and system configuration within `timeout`; one connection per
        gateway and process at a time."""
    @property
    def info(self) -> GatewayInfo: ...
    @property
    def online(self) -> bool:
        """True while serving (after the first read)."""
    async def detect(self, catalog: Catalog, *, language: str, expert: bool) -> Installation: ...
    async def start(self, installation: Installation, *, poll_interval: float) -> None: ...
    def changes(self) -> ChangeStream:
        """Consumed once: batches of changes, the whole first read first; a batch whenever
        `online` flips; ends after `close()`. When supervision gives up it raises
        `LogonRefused` (the password changed) or `GatewayError` (a different gateway answers)."""
    async def write(self, *, device: str, key: str, payload: str) -> State | None:
        """Validates, writes and returns the state read back."""
    async def close(self, *, timeout: float = 10.0) -> None:
        """Idempotent; waits at most `timeout` seconds."""

class FakeGateway:
    """Only through `wism.testing`."""

    def __new__(
        cls,
        *,
        password: str,
        host: str | None = None,
        port: int = 9092,
        serial_number: str | None = "FAKE00000001",
        gateway_type: str = "ISM7",
        firmware: str = "4.50",
        reconnect_delay: float = 0.05,
    ) -> Self: ...
    @staticmethod
    def reference(
        *,
        password: str,
        host: str | None = None,
        port: int = 9092,
        serial_number: str | None = "FAKE00000001",
        gateway_type: str = "ISM7",
        firmware: str = "4.50",
        reconnect_delay: float = 0.05,
    ) -> FakeGateway: ...
    @property
    def host(self) -> str: ...
    @property
    def port(self) -> int: ...
    def add_bus_device(
        self,
        *,
        bus_address: int,
        device_id: int,
        software_version: int,
        software_revision: int,
        config: int,
    ) -> None: ...
    def set_value(self, bus_address: int, infonumber: int, value: int | None) -> None: ...
    def value(self, bus_address: int, infonumber: int) -> int | None: ...
    def subscribed(self) -> list[tuple[int, int]]: ...
    def writes(self) -> list[dict[str, int | None]]: ...
    def refuse_logon(self, reason: str | None) -> None: ...
    def set_password(self, password: str) -> None: ...
    def set_unreachable(self, unreachable: bool) -> None: ...
    def reject_writes(self, reject: bool) -> None: ...
    def pause(self, paused: bool) -> None: ...
    def hold_subscriptions(self, held: bool) -> None:
        """Push subscriptions wait unanswered while held; other requests are answered."""
    def disconnect(self) -> None: ...
    def stats(self) -> dict[str, int]: ...

def load_identity(pkcs12: bytes, password: str) -> str: ...
def default_client_cert() -> tuple[bytes, str]:
    """The official client certificate built into wism: `(pkcs12, password)`."""
def openssl_version() -> str: ...
async def handshake(host: str, port: int, pkcs12: bytes, password: str) -> str: ...
