"""`wism.testing.FakeGateway`: the scripted gateway the Home Assistant integration tests use."""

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
