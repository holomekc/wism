"""Types of the Python API that exist only in Python."""

from decimal import Decimal
from typing import TypeAlias

__all__ = ["State"]

# A plain alias (not `type State = ...`), so the runtime object is the union itself.
State: TypeAlias = Decimal | int | bool | str  # noqa: UP040
"""A value as Home Assistant shows it: a number, an option key, on/off or text."""
