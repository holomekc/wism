"""wism's exceptions. All derive from `WismError`.

They are defined in Python, so the Rust extension can raise them without holding the GIL:
it hands over the arguments, and Python builds the exception when it is raised.
"""

__all__ = [
    "CatalogError",
    "CommandError",
    "ConvertError",
    "GatewayError",
    "GatewayUnreachable",
    "InstallationChanged",
    "InvalidValueError",
    "LogonRefused",
    "TlsError",
    "UsageError",
    "WismError",
]


class WismError(Exception):
    """Base class of all wism errors."""

    retry_after: float | None
    """wism's reconnect delay in seconds, if the error carries one."""

    def __init__(self, message: str = "", retry_after: float | None = None) -> None:
        super().__init__(message)
        self.retry_after = retry_after


class CatalogError(WismError):
    """The catalog cannot be loaded."""


class ConvertError(WismError):
    """Raw telegram data cannot be decoded."""


class CommandError(WismError):
    """A write that the WOLF data does not allow; nothing was sent."""


class TlsError(WismError):
    """The TLS connection to the gateway failed (also: its certificate is not trusted), or
    the client certificate cannot be read."""


class GatewayUnreachable(WismError):
    """The gateway cannot be reached (TCP, timeout, connection lost before logon), or the
    previous session of this process to it is still closing."""


class LogonRefused(WismError):
    """The gateway refused the logon, or another connection to it is open."""

    reason: str | None
    """`invalid_credentials`, `busy`, `pending`, `error` or what the gateway sent."""

    def __init__(
        self, message: str = "", retry_after: float | None = None, reason: str | None = None
    ) -> None:
        super().__init__(message, retry_after)
        self.reason = reason


class GatewayError(WismError):
    """The gateway rejected a request, failed, is offline or starting, a different gateway
    answers, or the session is closed."""


class UsageError(WismError, RuntimeError):
    """The API was used in a way it does not support, such as consuming `changes()` twice."""


class InvalidValueError(WismError, ValueError):
    """An argument is out of range or does not belong to this gateway."""


class InstallationChanged(WismError):
    """A reconnect detected other devices or parameters than `detect` did; detect again.

    Raised by `changes()`; serving has stopped then.
    """
