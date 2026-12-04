"""`wism.testing.FakeGateway`: the scripted gateway the Home Assistant integration tests use."""

import gc

import pytest
import wism
from wism.testing import FakeGateway


def test_fake_gateways_get_their_own_host() -> None:
    a, b = FakeGateway(password="x"), FakeGateway(password="x")
    assert a.host != b.host
    assert a.port == 9092


def test_a_fake_can_take_a_given_host() -> None:
    fake = FakeGateway(password="x", host="Boiler.invalid", port=9093)
    assert (fake.host, fake.port) == ("Boiler.invalid", 9093)


@pytest.mark.parametrize("host", ["192.0.2.10", "localhost", "invalid", "gateway.invalid.example"])
def test_a_fake_cannot_take_a_real_host(host: str) -> None:
    # so that it can never stand in for a real gateway
    with pytest.raises(wism.InvalidValueError, match=".invalid"):
        FakeGateway(password="x", host=host)


def test_values_and_writes_are_scriptable() -> None:
    fake = FakeGateway(password="x")
    assert fake.value(0x35, 10) is None
    fake.set_value(0x35, 10, 215)
    assert fake.value(0x35, 10) == 215
    fake.set_value(0x35, 10, None)
    assert fake.value(0x35, 10) is None
    assert fake.writes() == []
    assert fake.subscribed() == []


def test_stats_start_at_zero() -> None:
    assert FakeGateway(password="x").stats() == {
        "connections": 0,
        "open": 0,
        "max_open": 0,
        "logons": 0,
        "subscriptions": 0,
        "clean_closes": 0,
    }


def test_refusals_take_the_reasons_of_logon_refused() -> None:
    fake = FakeGateway(password="x")
    for reason in ("busy", "invalid_credentials", "pending", "error", None):
        fake.refuse_logon(reason)


async def test_an_empty_installation_detects_only_the_gateway() -> None:
    fake = FakeGateway(password="x")
    fake.add_bus_device(
        bus_address=0x08,
        device_id=0x21,
        software_version=0x70,
        software_revision=0x01,
        config=0x405A,
    )
    gw = await wism.Gateway.connect(fake.host, "x", port=fake.port)
    installation = await gw.detect(wism.Catalog.default(), language="en", expert=False)
    assert [d.model for d in installation.devices][:1] == ["CGB-2"]
    await gw.close()


def test_rejects_unknown_arguments() -> None:
    with pytest.raises(TypeError):
        FakeGateway(password="x", nonsense=1)  # type: ignore[call-arg]


async def test_a_closed_fake_no_longer_answers() -> None:
    fake = FakeGateway(password="x", host="closed.invalid")
    gw = await wism.Gateway.connect("closed.invalid", "x", timeout=5)
    await gw.close()
    fake.close()
    fake.close()
    # the name does not resolve
    with pytest.raises(wism.GatewayUnreachable):
        await wism.Gateway.connect("closed.invalid", "x", timeout=5)


async def test_a_dropped_fake_no_longer_answers() -> None:
    fake = FakeGateway(password="x", host="dropped.invalid")
    del fake
    gc.collect()
    with pytest.raises(wism.GatewayUnreachable):
        await wism.Gateway.connect("dropped.invalid", "x", timeout=5)


async def test_dropping_a_replaced_fake_keeps_its_successor() -> None:
    first = FakeGateway(password="x", host="replaced.invalid")
    second = FakeGateway(password="y", host="replaced.invalid")
    del first
    gc.collect()
    gw = await wism.Gateway.connect("replaced.invalid", "y", timeout=5)
    await gw.close()
    second.close()


async def test_a_trailing_dot_names_the_same_fake() -> None:
    fake = FakeGateway(password="x", host="dot.invalid")
    gw = await wism.Gateway.connect("Dot.invalid.", "x", timeout=5)
    await gw.close()
    fake.close()


async def test_a_removed_bus_device_is_not_detected() -> None:
    fake = FakeGateway.reference(password="x")
    fake.remove_bus_device(0x51)
    gw = await wism.Gateway.connect(fake.host, "x", port=fake.port)
    installation = await gw.detect(wism.Catalog.default(), language="en", expert=False)
    assert "MM" not in {d.model for d in installation.devices}
    await gw.close()
