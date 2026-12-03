"""`wism.testing.FakeGateway`: the scripted gateway the Home Assistant integration tests use."""

import gc
import socket

import pytest

import wism
from wism.testing import FakeGateway


def test_fake_gateways_get_their_own_host():
    a, b = FakeGateway(password="x"), FakeGateway(password="x")
    assert a.host != b.host
    assert a.port == 9092


def test_a_fake_can_take_a_given_host():
    fake = FakeGateway(password="x", host="192.0.2.10", port=9093)
    assert (fake.host, fake.port) == ("192.0.2.10", 9093)


def test_values_and_writes_are_scriptable():
    fake = FakeGateway(password="x")
    assert fake.value(0x35, 10) is None
    fake.set_value(0x35, 10, 215)
    assert fake.value(0x35, 10) == 215
    fake.set_value(0x35, 10, None)
    assert fake.value(0x35, 10) is None
    assert fake.writes() == []
    assert fake.subscribed() == []


def test_stats_start_at_zero():
    assert FakeGateway(password="x").stats() == {
        "connections": 0,
        "open": 0,
        "max_open": 0,
        "logons": 0,
        "subscriptions": 0,
        "clean_closes": 0,
    }


def test_refusals_take_the_reasons_of_logon_refused():
    fake = FakeGateway(password="x")
    for reason in ("busy", "invalid_credentials", "pending", "error", None):
        fake.refuse_logon(reason)


async def test_an_empty_installation_detects_only_the_gateway():
    fake = FakeGateway(password="x")
    fake.add_bus_device(bus_address=0x08, device_id=0x21, software_version=0x70,
                        software_revision=0x01, config=0x405A)
    gw = await wism.Gateway.connect(fake.host, "x", port=fake.port)
    installation = await gw.detect(wism.Catalog.default(), language="en", expert=False)
    assert [d.model for d in installation.devices][:1] == ["CGB-2"]
    await gw.close()


def test_rejects_unknown_arguments():
    with pytest.raises(TypeError):
        FakeGateway(password="x", nonsense=1)


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


async def test_a_closed_fake_no_longer_answers():
    port = free_port()
    fake = FakeGateway(password="x", host="127.0.0.1", port=port)
    gw = await wism.Gateway.connect("127.0.0.1", "x", port=port, timeout=5)
    await gw.close()
    fake.close()
    fake.close()
    # a real (refused) TCP connection now
    with pytest.raises(wism.GatewayUnreachable):
        await wism.Gateway.connect("127.0.0.1", "x", port=port, timeout=5)


async def test_a_dropped_fake_no_longer_answers():
    port = free_port()
    fake = FakeGateway(password="x", host="127.0.0.1", port=port)
    del fake
    gc.collect()
    with pytest.raises(wism.GatewayUnreachable):
        await wism.Gateway.connect("127.0.0.1", "x", port=port, timeout=5)


async def test_dropping_a_replaced_fake_keeps_its_successor():
    port = free_port()
    first = FakeGateway(password="x", host="127.0.0.1", port=port)
    second = FakeGateway(password="y", host="127.0.0.1", port=port)
    del first
    gc.collect()
    gw = await wism.Gateway.connect("127.0.0.1", "y", port=port, timeout=5)
    await gw.close()
    second.close()
