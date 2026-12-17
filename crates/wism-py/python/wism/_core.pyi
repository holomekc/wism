"""Type stubs of the Rust extension module."""

from collections.abc import AsyncIterator, Mapping, Sequence
from os import PathLike
from typing import Literal, Self, final

from wism._types import State

__version__: str
__all__ = [
    "Catalog",
    "Change",
    "ChangeStream",
    "Device",
    "Entity",
    "Gateway",
    "GatewayInfo",
    "Installation",
    "Parameter",
    "default_client_cert",
    "handshake",
    "load_identity",
    "openssl_version",
]

@final
class Catalog:
    @staticmethod
    def from_json(json: str, *, languages: Sequence[str] | None = None) -> Catalog:
        """With every language, or only the first of `languages` the catalog has (German
        if none): a few hundred kilobytes instead of about ten megabytes."""
    @staticmethod
    def load(path: str | PathLike[str], *, languages: Sequence[str] | None = None) -> Catalog:
        """See `from_json`. Blocking; run it in an executor."""
    @staticmethod
    def default(*, languages: Sequence[str] | None = None) -> Catalog:
        """The catalog built into wism, see `from_json`. Blocking; run it in an executor."""
    @property
    def source(self) -> str: ...
    @property
    def languages(self) -> list[str]:
        """Every language of the catalog, also those not loaded."""
    @property
    def language(self) -> str | None:
        """The one language loaded; None if all are."""
    def translate(self, german: str, language: str) -> str: ...
    def describe(
        self,
        ptid: int,
        *,
        writable: bool = False,
        expert: bool = False,
        language: str = "de",
    ) -> Parameter | None: ...

@final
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

@final
class Connection:
    @property
    def online(self) -> bool:
        """A session serves values (after its first read)."""
    @property
    def reason(self) -> Literal["unreachable", "tls", "logon_refused", "failed"] | None:
        """Why the last attempt failed; None while online and until an attempt fails."""
    @property
    def error(self) -> str | None:
        """The error of the last failed attempt."""
    @property
    def next_attempt(self) -> float | None:
        """When the next attempt follows, in seconds since the epoch (as `time.time()`)."""

@final
class GatewayInfo:
    @property
    def identity(self) -> str:
        """Stable per gateway and never its address: a hash of its serial number."""
    @property
    def identities(self) -> list[str]:
        """Every id the gateway can be recognized by (serial number and MAC address,
        hashed), `identity` first. A firmware update that adds a serial number changes
        `identity`, but the MAC address's id stays among these."""
    @property
    def type(self) -> str:
        """E.g. `ISM7` or `Link`."""
    @property
    def firmware(self) -> str | None: ...

@final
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
    def state_keys(self) -> Mapping[int, str] | None:
        """Option key to state key, in display order: language-neutral (`[a-z0-9_]`), unique
        within the entity, translated as `entity.<platform>.<translation_key>.state.<key>` in
        the Home Assistant integration's translation files."""
    @property
    def translation_key(self) -> str | None:
        """Key of the name in the Home Assistant integration's translation files; `None` for
        parameters of a catalog other than the built-in one."""
    @property
    def translation_placeholders(self) -> dict[str, str]:
        """Placeholders of the translated name: `code`, the service code of installer
        parameters."""
    @property
    def entity_category(self) -> str | None: ...
    @property
    def enabled_by_default(self) -> bool: ...
    @property
    def display_precision(self) -> int | None: ...
    @property
    def sampling(self) -> Literal["fast", "measured", "slow"]:
        """How often the gateway samples the value by default. `Gateway.start(overrides=...)`
        changes what is subscribed, not this."""

@final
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
    def translation_key(self) -> str | None:
        """Key of the name in the Home Assistant integration's translation files; `None` if
        the name has none (it reads the same in every language)."""
    @property
    def translation_placeholders(self) -> dict[str, str]:
        """Placeholders of the translated name: `index` for devices that share a name."""
    @property
    def entities(self) -> Sequence[Entity]: ...

@final
class Installation:
    @property
    def devices(self) -> Sequence[Device]: ...

@final
class Change:
    @property
    def device(self) -> str: ...
    @property
    def key(self) -> str: ...
    @property
    def state(self) -> State | None: ...

@final
class ChangeStream(AsyncIterator[Sequence[Change]]):
    def __aiter__(self) -> Self: ...
    async def __anext__(self) -> Sequence[Change]: ...

@final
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
        verify_certificate: bool = True,
    ) -> Gateway:
        """TCP, TLS, logon and system configuration within `timeout`; one connection per
        gateway and process at a time. The gateway certificate is verified against the
        built-in WOLF root unless `verify_certificate` is false."""
    @property
    def info(self) -> GatewayInfo: ...
    @property
    def online(self) -> bool:
        """True while serving (after the first read)."""
    @property
    def connection(self) -> Connection:
        """Online, or why connecting fails and when the next attempt follows."""
    async def detect(self, catalog: Catalog, *, language: str, expert: bool) -> Installation:
        """Names and option texts in `language`; translation keys do not need it (load the
        catalog with `languages=["de"]` when only they are used)."""
    async def start(
        self,
        installation: Installation,
        *,
        fast_sampling: int = 60,
        measured_sampling: int = 60,
        slow_sampling: int = 300,
        overrides: dict[str, str] | None = None,
    ) -> None:
        """Subscribes every value; the gateway samples each value with the interval of its
        class (seconds, 10 to 65535) and pushes changes. `overrides` moves single values
        (`"device/key"`) to another class (`"fast"`, `"measured"` or `"slow"`); values that
        are not served are ignored."""
    def changes(self) -> ChangeStream:
        """Consumed once: batches of changes, the whole first read first; a batch whenever
        `online` flips or an attempt to connect fails; ends after `close()`. When supervision gives up it raises
        `LogonRefused` (the password changed), `GatewayError` (a different gateway answers)
        or `InstallationChanged` (a reconnect detected other devices or parameters)."""
    async def write(self, *, device: str, key: str, payload: str) -> State | None:
        """Validates, writes and returns the state read back."""
    async def close(self, *, timeout: float = 10.0) -> None:
        """Idempotent; waits at most `timeout` seconds."""

@final
class FakeGateway:
    """Only through `wism.testing`. Hosts end in `.invalid`."""

    def __new__(
        cls,
        *,
        password: str,
        host: str | None = None,
        port: int = 9092,
        serial_number: str | None = "FAKE00000001",
        mac_address: str | None = "02:00:00:00:00:01",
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
        mac_address: str | None = "02:00:00:00:00:01",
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
    def remove_bus_device(self, bus_address: int) -> None:
        """Removes a device from the system configuration; the next detection misses it."""
    def set_value(self, bus_address: int, infonumber: int, value: int | None) -> None: ...
    def value(self, bus_address: int, infonumber: int) -> int | None: ...
    def subscribed(self) -> list[tuple[int, int]]: ...
    def sampling(self) -> dict[tuple[int, int], int]:
        """The sampling interval in seconds per subscribed `(bus_address, infonumber)`."""
    def writes(self) -> list[dict[str, int | None]]: ...
    def refuse_logon(self, reason: str | None) -> None: ...
    def set_identity(self, *, serial_number: str | None, mac_address: str | None) -> None:
        """What the gateway reports about itself from the next logon on."""
    def set_password(self, password: str) -> None: ...
    def set_unreachable(self, unreachable: bool) -> None: ...
    def reject_writes(self, reject: bool) -> None: ...
    def pause(self, paused: bool) -> None: ...
    def hold_subscriptions(self, held: bool) -> None:
        """Push subscriptions wait unanswered while held; other requests are answered."""
    def disconnect(self) -> None: ...
    def stats(self) -> dict[str, int]: ...
    def close(self) -> None:
        """Stops answering at its address (also when dropped); open sessions stay."""

def load_identity(pkcs12: bytes, password: str) -> str: ...
def default_client_cert() -> tuple[bytes, str]:
    """The official client certificate built into wism: `(pkcs12, password)`."""

def openssl_version() -> str: ...
async def handshake(host: str, port: int, pkcs12: bytes, password: str) -> str: ...
