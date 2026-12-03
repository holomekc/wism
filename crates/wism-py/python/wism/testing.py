"""Test doubles for code that uses wism, such as the Home Assistant integration's tests.

`FakeGateway` speaks the gateway protocol in memory: `wism.Gateway.connect(fake.host,
password, port=fake.port)` runs the real session, detection, serving and supervision
against it, with short reconnect delays (`reconnect_delay`).
"""

from wism._core import FakeGateway

__all__ = ["FakeGateway"]
