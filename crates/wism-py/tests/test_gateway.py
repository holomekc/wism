"""The Gateway API as the Home Assistant integration uses it, against `wism.testing.FakeGateway`.

The fake speaks the gateway protocol in memory, so these tests run the real session,
detection with the built-in catalog, serving, supervision and the per-host guard.
"""

import asyncio
import gc
import logging
import os
import pickle
import re
import ssl
import subprocess
import sys
import time
from collections.abc import Callable, Sequence
from decimal import Decimal
from typing import Any

import pytest
import wism
from wism.testing import FakeGateway

PASSWORD = "secret"


@pytest.fixture(scope="session")
def catalog() -> wism.Catalog:
    return wism.Catalog.default()


@pytest.fixture
def fake() -> FakeGateway:
    return FakeGateway.reference(password=PASSWORD)


async def eventually(condition: Callable[[], object], timeout: float = 5.0) -> None:
    deadline = asyncio.get_running_loop().time() + timeout
    while not condition():
        if asyncio.get_running_loop().time() > deadline:
            raise AssertionError("condition not reached")
        await asyncio.sleep(0.01)


async def connect(fake: FakeGateway, **kwargs: Any) -> wism.Gateway:
    return await wism.Gateway.connect(fake.host, PASSWORD, port=fake.port, **kwargs)


async def started(
    fake: FakeGateway, catalog: wism.Catalog, **detect: Any
) -> tuple[wism.Gateway, wism.Installation]:
    gw = await connect(fake)
    installation = await gw.detect(
        catalog, language=detect.get("language", "en"), expert=detect.get("expert", False)
    )
    await gw.start(installation)
    return gw, installation


def entity(
    installation: wism.Installation, platform: str, **where: object
) -> tuple[wism.Device, wism.Entity]:
    for device in installation.devices:
        for e in device.entities:
            if e.platform == platform and all(getattr(e, k) == v for k, v in where.items()):
                return device, e
    raise AssertionError(f"no {platform} entity")


# Connecting


async def test_connects_and_reports_what_the_gateway_is(fake: FakeGateway) -> None:
    gw = await connect(fake)
    try:
        assert gw.info.type == "ISM7"
        assert gw.info.firmware == "4.50"
        assert isinstance(gw.info.identity, str) and gw.info.identity
        assert not gw.online
    finally:
        await gw.close()


async def test_the_identity_is_stable_private_and_unique(fake: FakeGateway) -> None:
    first = await connect(fake)
    identity = first.info.identity
    await first.close()
    second = await connect(fake)
    assert second.info.identity == identity
    await second.close()
    assert fake.host not in identity
    assert "FAKE00000001" not in identity.upper()

    other = FakeGateway.reference(password=PASSWORD, serial_number="FAKE00000002")
    gw = await connect(other)
    assert gw.info.identity != identity
    await gw.close()


async def test_without_a_serial_number_the_lan_mac_address_identifies_the_gateway() -> None:
    by_mac = FakeGateway.reference(
        password=PASSWORD, serial_number=None, mac_address="02:00:00:00:00:01"
    )
    by_serial = FakeGateway.reference(password=PASSWORD, serial_number="020000000001")
    identities = []
    for fake in (by_mac, by_serial):
        gw = await connect(fake)
        identities.append(gw.info.identity)
        await gw.close()
    assert identities[0] == identities[1]


async def test_a_gateway_without_serial_number_and_mac_address_is_refused() -> None:
    fake = FakeGateway.reference(password=PASSWORD, serial_number=None, mac_address=None)
    with pytest.raises(wism.GatewayError, match="neither a serial number nor a MAC address"):
        await connect(fake)
    await eventually(lambda: fake.stats()["open"] == 0)


async def test_a_wrong_password_is_refused(fake: FakeGateway) -> None:
    with pytest.raises(wism.LogonRefused) as err:
        await wism.Gateway.connect(fake.host, "wrong", port=fake.port)
    assert err.value.reason == "invalid_credentials"
    assert isinstance(err.value, wism.WismError)
    await eventually(lambda: fake.stats()["open"] == 0)


async def test_a_busy_gateway_is_refused_with_a_retry_delay(fake: FakeGateway) -> None:
    fake.refuse_logon("busy")
    with pytest.raises(wism.LogonRefused) as err:
        await connect(fake)
    assert err.value.reason == "busy"
    assert err.value.retry_after is not None and err.value.retry_after > 0


async def test_an_unreachable_gateway(fake: FakeGateway) -> None:
    fake.set_unreachable(True)
    with pytest.raises(wism.GatewayUnreachable) as err:
        await connect(fake)
    assert err.value.retry_after is not None and err.value.retry_after > 0
    assert err.value.retry_after <= 1.0, "the fake's reconnect delay"


async def test_errors_without_a_delay_have_retry_after_none() -> None:
    assert wism.WismError("x").retry_after is None
    assert wism.CommandError("x").retry_after is None


def test_errors_carry_their_message_delay_and_reason() -> None:
    err = wism.LogonRefused("refused", 5.0, "busy")
    assert (str(err), err.retry_after, err.reason) == ("refused", 5.0, "busy")
    assert wism.LogonRefused("refused").reason is None
    assert str(wism.GatewayUnreachable("gone", retry_after=30.0)) == "gone"


def test_errors_survive_pickling() -> None:
    for err in (
        wism.LogonRefused("refused", 5.0, "busy"),
        wism.GatewayUnreachable("gone", retry_after=30.0),
        wism.UsageError("twice"),
    ):
        copy = pickle.loads(pickle.dumps(err))
        assert type(copy) is type(err)
        assert str(copy) == str(err)
        assert copy.retry_after == err.retry_after
        assert getattr(copy, "reason", None) == getattr(err, "reason", None)


def test_wrong_use_raises_wism_errors_of_the_builtin_kinds() -> None:
    assert issubclass(wism.UsageError, wism.WismError)
    assert issubclass(wism.UsageError, RuntimeError)
    assert issubclass(wism.InvalidValueError, wism.WismError)
    assert issubclass(wism.InvalidValueError, ValueError)


async def test_a_connect_timeout_leaves_the_gateway_clean(fake: FakeGateway) -> None:
    fake.pause(True)
    with pytest.raises(wism.GatewayUnreachable, match="timed out") as err:
        await connect(fake, timeout=0.2)
    # wism counts the timeout as a failed attempt
    assert err.value.retry_after is not None and 0 < err.value.retry_after <= 1.0
    fake.pause(False)
    # The abandoned attempt finishes in the background and closes its session.
    await eventually(lambda: fake.stats()["open"] == 0)
    gw = await connect(fake)
    await gw.close()
    assert fake.stats()["max_open"] == 1


async def test_a_cancelled_connect_closes_its_session(fake: FakeGateway) -> None:
    fake.pause(True)
    task = asyncio.create_task(connect(fake))
    await eventually(lambda: fake.stats()["open"] == 1)
    task.cancel()
    with pytest.raises(asyncio.CancelledError):
        await task
    assert fake.stats()["open"] == 1, "cancelling does not drop the connection"
    fake.pause(False)
    await eventually(lambda: fake.stats()["open"] == 0)
    assert fake.stats()["clean_closes"] == 1


async def test_one_connection_per_gateway_at_a_time(fake: FakeGateway) -> None:
    first = await connect(fake)
    # not refused by the gateway: the earlier session of this process holds it
    with pytest.raises(wism.GatewayUnreachable, match="still open or closing") as err:
        await connect(fake, timeout=0.2)
    assert err.value.retry_after is None
    waiting = asyncio.create_task(connect(fake))
    await asyncio.sleep(0.1)
    assert not waiting.done()
    await first.close()
    second = await asyncio.wait_for(waiting, 5)
    await second.close()
    assert fake.stats()["logons"] == 2


async def test_the_event_loop_keeps_running_while_rust_waits(fake: FakeGateway) -> None:
    fake.pause(True)
    task = asyncio.create_task(connect(fake))
    ticks = 0
    for _ in range(10):
        await asyncio.sleep(0.01)
        ticks += 1
    assert ticks == 10 and not task.done()
    fake.pause(False)
    await (await task).close()


# Detection


async def test_detects_the_installation(fake: FakeGateway, catalog: wism.Catalog) -> None:
    gw = await connect(fake)
    installation = await gw.detect(catalog, language="en", expert=False)
    await gw.close()
    slugs = [d.slug for d in installation.devices]
    assert slugs[:2] == ["cgb_2_1", "bm_2_0"]
    device = installation.devices[0]
    assert device.model == "CGB-2"
    assert device.name
    assert device.via is None
    # hosted devices (a mixer circuit on its mixer module) name their host
    via = {d.slug: d.via for d in installation.devices}
    assert via["mk_bm_2_1"] == "mm_1"
    assert all(host in via and host != slug for slug, host in via.items() if host)
    assert all(e.enabled_by_default for d in installation.devices for e in d.entities)
    assert all(e.entity_category is None for d in installation.devices for e in d.entities)

    _, sensor = entity(installation, "sensor", unit="°C")
    assert sensor.key.isdigit()
    assert sensor.device_class == "temperature"
    assert sensor.state_class == "measurement"
    assert sensor.min is None
    _, number = entity(installation, "number")
    assert isinstance(number.min, float) and isinstance(number.step, float)
    _, select = entity(installation, "select")
    assert isinstance(select.options, dict)
    assert all(isinstance(k, int) and isinstance(v, str) for k, v in select.options.items())


async def test_installer_parameters_and_language(fake: FakeGateway, catalog: wism.Catalog) -> None:
    gw = await connect(fake)
    expert = await gw.detect(catalog, language="de", expert=True)
    await gw.close()
    entities = [e for d in expert.devices for e in d.entities]
    hidden = [e for e in entities if not e.enabled_by_default]
    assert hidden
    assert {e.entity_category for e in hidden} <= {"config", "diagnostic"}
    assert expert.devices[0].name != ""


async def test_devices_and_entities_carry_translation_keys(fake: FakeGateway) -> None:
    # Home Assistant names them from its translation files: no texts need to be loaded.
    catalog = wism.Catalog.default(languages=["de"])
    gw = await connect(fake)
    installation = await gw.detect(catalog, language="de", expert=True)
    await gw.close()
    keys = re.compile(r"^[a-z0-9]+(_[a-z0-9]+)*$")
    for device in installation.devices:
        assert device.translation_key is not None
        assert keys.match(device.translation_key), device.translation_key
        assert isinstance(device.translation_placeholders, dict)
        for e in device.entities:
            assert e.translation_key is not None, e
            assert keys.match(e.translation_key), e.translation_key
            if e.options is None:
                assert e.state_keys is None
                continue
            # one state key per option, in the same order, unique within the entity
            assert e.state_keys is not None
            assert list(e.state_keys) == list(e.options)
            states = list(e.state_keys.values())
            assert len(set(states)) == len(states)
            assert all(keys.match(state) for state in states)

    # installer parameters show their service code through a placeholder
    coded = [
        e
        for d in installation.devices
        for e in d.entities
        if e.translation_key.endswith("_code")  # type: ignore[union-attr]
    ]
    assert coded
    assert all(set(e.translation_placeholders) == {"code"} for e in coded)
    assert all(e.entity_category is not None for e in coded)


async def test_refuses_to_detect_in_a_language_the_catalog_did_not_load(
    fake: FakeGateway,
) -> None:
    gw = await connect(fake)
    catalog = wism.Catalog.default(languages=["en"])
    with pytest.raises(ValueError, match="fr"):
        await gw.detect(catalog, language="fr", expert=False)
    # German, the language of the catalog itself, and the loaded one work
    assert (await gw.detect(catalog, language="de", expert=False)).devices
    assert (await gw.detect(catalog, language="en", expert=False)).devices
    await gw.close()


async def test_a_cancelled_detect_does_not_drop_the_session(
    fake: FakeGateway, catalog: wism.Catalog
) -> None:
    gw = await connect(fake)
    fake.pause(True)
    task = asyncio.ensure_future(gw.detect(catalog, language="en", expert=False))
    await asyncio.sleep(0.1)
    task.cancel()
    with pytest.raises(asyncio.CancelledError):
        await task
    assert fake.stats()["open"] == 1
    fake.pause(False)
    installation = await gw.detect(catalog, language="en", expert=False)
    assert installation.devices
    await gw.close()
    assert fake.stats()["clean_closes"] == 1


# Serving


async def test_the_first_read_is_the_first_batch(fake: FakeGateway, catalog: wism.Catalog) -> None:
    gw, installation = await started(fake, catalog)
    # Nothing is lost between start and the first iteration.
    await asyncio.sleep(0.2)
    changes = gw.changes()
    batch = await asyncio.wait_for(anext(changes), 5)
    assert gw.online
    keys = {(c.device, c.key) for c in batch}
    served = {(d.slug, e.key) for d in installation.devices for e in d.entities}
    assert len(keys) > 10 and keys <= served
    states = [c.state for c in batch]
    assert all(s is None or isinstance(s, Decimal | int | bool | str) for s in states)
    await gw.close()


async def test_a_late_consumer_gets_the_whole_first_read(
    fake: FakeGateway, catalog: wism.Catalog
) -> None:
    # The subscription, which reads the first values, is not answered yet.
    fake.hold_subscriptions(True)
    gw, _ = await started(fake, catalog, expert=True)
    await asyncio.sleep(0.3)
    first = asyncio.ensure_future(anext(gw.changes()))
    await asyncio.sleep(0.2)
    assert not gw.online
    assert not first.done(), "a partial first read is not a batch"
    fake.hold_subscriptions(False)
    batch = await asyncio.wait_for(first, 5)
    assert gw.online
    await gw.close()
    # the same as the first batch of a gateway that answers at once
    other = FakeGateway.reference(password=PASSWORD)
    gw, _ = await started(other, catalog, expert=True)
    complete = await asyncio.wait_for(anext(gw.changes()), 5)
    await gw.close()
    assert {(c.device, c.key) for c in batch} == {(c.device, c.key) for c in complete}


async def test_pushed_values_arrive_as_changes(fake: FakeGateway, catalog: wism.Catalog) -> None:
    gw, _ = await started(fake, catalog)
    changes = gw.changes()
    await anext(changes)
    bus_address, infonumber = fake.subscribed()[0]
    fake.set_value(bus_address, infonumber, 77)
    batch = await asyncio.wait_for(anext(changes), 5)
    assert batch
    assert all(isinstance(c, wism.Change) for c in batch)
    await gw.close()


async def test_writes_return_the_state_read_back(fake: FakeGateway, catalog: wism.Catalog) -> None:
    gw, installation = await started(fake, catalog)
    changes = gw.changes()
    await anext(changes)
    device, switch = entity(installation, "switch")
    state = await gw.write(device=device.slug, key=switch.key, payload="on")
    assert state is True
    assert fake.writes()[-1]["value"] == 1
    await gw.close()


async def test_invalid_writes_are_refused_before_anything_is_sent(
    fake: FakeGateway, catalog: wism.Catalog
) -> None:
    gw, installation = await started(fake, catalog)
    await anext(gw.changes())
    device, number = entity(installation, "number")
    with pytest.raises(wism.CommandError):
        await gw.write(device=device.slug, key=number.key, payload="not a number")
    device, sensor = entity(installation, "sensor")
    with pytest.raises(wism.CommandError):
        await gw.write(device=device.slug, key=sensor.key, payload="1")
    assert fake.writes() == []
    await gw.close()


async def test_a_rejected_write_raises_gateway_error(
    fake: FakeGateway, catalog: wism.Catalog
) -> None:
    gw, installation = await started(fake, catalog)
    await anext(gw.changes())
    fake.reject_writes(True)
    device, switch = entity(installation, "switch")
    with pytest.raises(wism.GatewayError):
        await gw.write(device=device.slug, key=switch.key, payload="on")
    await gw.close()


async def test_writing_before_start_raises_gateway_error(
    fake: FakeGateway, catalog: wism.Catalog
) -> None:
    gw = await connect(fake)
    with pytest.raises(wism.GatewayError):
        await gw.write(device="bm_2_0", key="1", payload="1")
    await gw.close()


async def test_reconnects_after_a_lost_connection(fake: FakeGateway, catalog: wism.Catalog) -> None:
    gw, _ = await started(fake, catalog)
    changes = gw.changes()
    await anext(changes)
    assert gw.online
    fake.disconnect()
    batch = await asyncio.wait_for(anext(changes), 5)
    assert not gw.online
    assert list(batch) == [] or all(hasattr(c, "state") for c in batch)
    # Supervised in Rust: back online after the (fake's short) reconnect delay.
    while not gw.online:
        await asyncio.wait_for(anext(changes), 5)
    assert fake.stats()["logons"] == 2
    assert fake.stats()["max_open"] == 1
    await gw.close()


async def until(changes: wism.ChangeStream, condition: Callable[[], object]) -> None:
    """Consumes batches until `condition` holds."""
    while not condition():
        await asyncio.wait_for(anext(changes), 5)


async def test_the_connection_tells_why_connecting_fails_and_when_it_retries(
    fake: FakeGateway, catalog: wism.Catalog
) -> None:
    gw, _ = await started(fake, catalog)
    changes = gw.changes()
    await anext(changes)
    assert gw.connection.online
    assert gw.connection.reason is None
    fake.set_unreachable(True)
    fake.disconnect()
    # A batch also when only the connection changes.
    await until(changes, lambda: gw.connection.reason is not None)
    connection = gw.connection
    assert not connection.online
    assert connection.reason == "unreachable"
    assert connection.error is not None and "unreachable" in connection.error
    assert connection.next_attempt is not None
    assert abs(connection.next_attempt - time.time()) < 5
    fake.set_unreachable(False)
    await until(changes, lambda: gw.connection.online)
    connection = gw.connection
    assert (connection.reason, connection.error, connection.next_attempt) == (None, None, None)
    await gw.close()


async def test_a_refused_logon_is_the_reason(fake: FakeGateway, catalog: wism.Catalog) -> None:
    gw, _ = await started(fake, catalog)
    changes = gw.changes()
    await anext(changes)
    fake.refuse_logon("busy")
    fake.disconnect()
    await until(changes, lambda: gw.connection.reason is not None)
    assert gw.connection.reason == "logon_refused"
    assert "Busy" in (gw.connection.error or "")
    fake.refuse_logon(None)
    await until(changes, lambda: gw.connection.online)
    await gw.close()


async def test_the_librarys_log_records_reach_python_logging(
    fake: FakeGateway, catalog: wism.Catalog, caplog: pytest.LogCaptureFixture
) -> None:
    gw, _ = await started(fake, catalog)
    changes = gw.changes()
    await anext(changes)
    fake.set_unreachable(True)
    fake.disconnect()
    await until(changes, lambda: gw.connection.reason is not None)
    await eventually(
        lambda: any(
            r.name.startswith("wism_bridge")
            and r.levelno == logging.WARNING
            and "connecting to the gateway failed" in r.getMessage()
            for r in caplog.records
        )
    )
    await gw.close()


async def test_supervision_gives_up_on_a_changed_password(
    fake: FakeGateway, catalog: wism.Catalog
) -> None:
    gw, _ = await started(fake, catalog)
    changes = gw.changes()
    await anext(changes)
    fake.set_password("changed")
    fake.disconnect()
    with pytest.raises(wism.LogonRefused) as err:
        async for _ in changes:
            pass
    assert err.value.reason == "invalid_credentials"
    assert not gw.online
    await gw.close()
    await eventually(lambda: fake.stats()["open"] == 0)


@pytest.mark.parametrize(
    ("serial_number", "mac_address", "message"),
    [
        ("FAKE00000002", None, "a different gateway answers"),
        (None, None, "no longer reports a serial number or MAC address"),
    ],
)
async def test_supervision_gives_up_when_the_gateway_is_not_the_same(
    fake: FakeGateway,
    catalog: wism.Catalog,
    serial_number: str | None,
    mac_address: str | None,
    message: str,
) -> None:
    gw, _ = await started(fake, catalog)
    changes = gw.changes()
    await anext(changes)
    fake.set_identity(serial_number=serial_number, mac_address=mac_address)
    fake.disconnect()
    with pytest.raises(wism.GatewayError, match=message):
        async for _ in changes:
            pass
    await gw.close()
    await eventually(lambda: fake.stats()["open"] == 0)


async def test_a_gateway_known_by_its_mac_address_may_start_to_report_a_serial_number(
    catalog: wism.Catalog,
) -> None:
    fake = FakeGateway.reference(password=PASSWORD, serial_number=None)
    gw, _ = await started(fake, catalog)
    identity = gw.info.identity
    changes = gw.changes()
    await anext(changes)
    fake.set_identity(serial_number="FAKE00000009", mac_address="02:00:00:00:00:01")
    fake.disconnect()
    while gw.online:
        await asyncio.wait_for(anext(changes), 5)
    while not gw.online:
        await asyncio.wait_for(anext(changes), 5)
    assert fake.stats()["logons"] == 2
    assert gw.info.identity == identity
    # but not another MAC address
    fake.set_identity(serial_number="FAKE00000009", mac_address="02:00:00:00:00:02")
    fake.disconnect()
    with pytest.raises(wism.GatewayError, match="a different gateway answers"):
        async for _ in changes:
            pass
    await gw.close()


async def test_changes_end_after_close(fake: FakeGateway, catalog: wism.Catalog) -> None:
    gw, _ = await started(fake, catalog)
    batches: list[Sequence[wism.Change]] = []

    async def consume() -> None:
        async for batch in gw.changes():
            batches.append(batch)

    consumer = asyncio.create_task(consume())
    await eventually(lambda: batches)
    await gw.close()
    await asyncio.wait_for(consumer, 5)
    stats = fake.stats()
    assert (stats["open"], stats["subscriptions"], stats["clean_closes"]) == (0, 0, 1)


async def test_changes_can_be_consumed_once(fake: FakeGateway, catalog: wism.Catalog) -> None:
    gw, _ = await started(fake, catalog)
    gw.changes()
    with pytest.raises(wism.UsageError):
        gw.changes()
    await gw.close()


async def test_close_is_idempotent_and_bounded(fake: FakeGateway, catalog: wism.Catalog) -> None:
    gw, _ = await started(fake, catalog)
    await anext(gw.changes())
    fake.pause(True)
    loop = asyncio.get_running_loop()
    begin = loop.time()
    await gw.close(timeout=0.3)
    assert loop.time() - begin < 2
    await gw.close(timeout=0.3)
    fake.pause(False)
    await eventually(lambda: fake.stats()["open"] == 0)


async def test_operations_after_close_raise_gateway_error(
    fake: FakeGateway, catalog: wism.Catalog
) -> None:
    gw = await connect(fake)
    await gw.close()
    with pytest.raises(wism.GatewayError):
        await gw.detect(catalog, language="en", expert=False)


async def test_a_dropped_gateway_closes_its_session(fake: FakeGateway) -> None:
    gw = await connect(fake)
    del gw
    gc.collect()
    await eventually(lambda: fake.stats()["open"] == 0)
    assert fake.stats()["clean_closes"] == 1


async def test_start_needs_an_installation_of_this_gateway(
    fake: FakeGateway, catalog: wism.Catalog
) -> None:
    first = await connect(fake)
    installation = await first.detect(catalog, language="en", expert=False)
    await first.close()
    second = await connect(fake)
    with pytest.raises(wism.InvalidValueError):
        await second.start(installation)
    await second.close()


async def test_sampling_intervals_are_at_least_ten_seconds(
    fake: FakeGateway, catalog: wism.Catalog
) -> None:
    gw = await connect(fake)
    installation = await gw.detect(catalog, language="en", expert=False)
    for name in ("fast_sampling", "measured_sampling", "slow_sampling"):
        for seconds in (9, 0, -1, 65536):
            interval: dict[str, Any] = {name: seconds}
            with pytest.raises(wism.InvalidValueError):
                await gw.start(installation, **interval)
    for overrides in ({"cgb_2_1/180005": "quick"}, {"180005": "fast"}):
        with pytest.raises(wism.InvalidValueError):
            await gw.start(installation, overrides=overrides)
    await gw.start(installation, fast_sampling=10, measured_sampling=30, slow_sampling=900)
    await asyncio.wait_for(anext(gw.changes()), 5)
    await gw.close()


# Read addresses of the reference installation's devices.
BUS_ADDRESS = {"cgb_2_1": 0x08, "mm_1": 0x51}


def telegram(catalog: wism.Catalog, device: str, key: str) -> tuple[int, int]:
    """Bus address and info number of a single-telegram value."""
    parameter = catalog.describe(int(key), language="en")
    assert parameter is not None
    assert len(parameter.telegrams) == 1
    return BUS_ADDRESS[device], parameter.telegrams[0]


async def test_values_are_sampled_by_class_and_overrides(
    fake: FakeGateway, catalog: wism.Catalog
) -> None:
    gw = await connect(fake)
    installation = await gw.detect(catalog, language="en", expert=True)
    classes = {(d.slug, e.key): e.sampling for d in installation.devices for e in d.entities}
    assert classes[("cgb_2_1", "180005")] == "fast"  # boiler temperature
    assert classes[("mm_1", "40027")] == "fast"  # mixer flow temperature
    assert classes[("cgb_2_1", "180141")] == "measured"  # boiler type
    assert classes[("cgb_2_1", "180113")] == "slow"  # a setting (HG01)
    await gw.start(
        installation,
        fast_sampling=10,
        measured_sampling=30,
        slow_sampling=900,
        overrides={"mm_1/40027": "slow", "cgb_2_1/180141": "fast", "xx_9/1": "fast"},
    )
    await asyncio.wait_for(anext(gw.changes()), 5)
    sampling = fake.sampling()
    assert sampling[telegram(catalog, "cgb_2_1", "180005")] == 10
    assert sampling[telegram(catalog, "mm_1", "40027")] == 900
    assert sampling[telegram(catalog, "cgb_2_1", "180141")] == 10
    assert sampling[telegram(catalog, "cgb_2_1", "180113")] == 900
    # the entities keep the class wism gave them
    assert installation.devices[0].entities[0].sampling in ("fast", "measured", "slow")
    await gw.close()


# Real TLS path (local servers only, never a heating gateway)


async def free_port() -> int:
    server = await asyncio.start_server(lambda r, w: None, "127.0.0.1", 0)
    port: int = server.sockets[0].getsockname()[1]
    server.close()
    await server.wait_closed()
    return port


async def test_a_refused_tcp_connection_is_unreachable_with_wisms_backoff() -> None:
    port = await free_port()
    with pytest.raises(wism.GatewayUnreachable) as err:
        await wism.Gateway.connect("127.0.0.1", PASSWORD, port=port, timeout=5)
    assert err.value.retry_after == 30.0


async def test_a_host_name_and_its_address_share_the_lease() -> None:
    # IPv4 is preferred where a name has both, for the lease and for the connection alike
    address = "127.0.0.1"
    writers: list[asyncio.StreamWriter] = []

    async def never_answer(reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        writers.append(writer)
        await reader.read()

    server = await asyncio.start_server(never_answer, address, 0)
    port = server.sockets[0].getsockname()[1]
    async with server:
        first = asyncio.ensure_future(
            wism.Gateway.connect("localhost", PASSWORD, port=port, timeout=1.5)
        )
        await asyncio.sleep(0.3)
        assert writers, "the name was dialed at its IPv4 address"
        with pytest.raises(wism.GatewayUnreachable, match="still open or closing"):
            await wism.Gateway.connect(address, PASSWORD, port=port, timeout=0.3)
        with pytest.raises(wism.GatewayUnreachable, match="timed out"):
            await first
        for writer in writers:
            writer.close()


async def test_a_failed_tls_handshake_is_a_tls_error() -> None:
    async def hang_up(_reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        writer.close()

    server = await asyncio.start_server(hang_up, "127.0.0.1", 0)
    port = server.sockets[0].getsockname()[1]
    async with server:
        with pytest.raises(wism.TlsError):
            await wism.Gateway.connect("127.0.0.1", PASSWORD, port=port, timeout=5)


async def test_an_unreadable_client_certificate_is_a_tls_error() -> None:
    port = await free_port()
    with pytest.raises(wism.TlsError):
        await wism.Gateway.connect(
            "127.0.0.1", PASSWORD, port=port, cert=b"not pkcs12", cert_password="x"
        )


def test_a_certificate_password_needs_a_certificate() -> None:
    with pytest.raises(wism.InvalidValueError):
        _ = wism.Gateway.connect("127.0.0.1", PASSWORD, cert_password="x")


THREADS = """
import asyncio, os
import wism
from wism.testing import FakeGateway

async def main():
    fake = FakeGateway.reference(password="secret")
    # Before a future completes: completing one starts a blocking thread as well.
    fake.pause(True)
    connecting = wism.Gateway.connect(fake.host, "secret", port=fake.port)
    await asyncio.sleep(0.2)  # threads name themselves once they run
    tasks = os.listdir("/proc/self/task")
    names = [open(f"/proc/self/task/{t}/comm").read().strip() for t in tasks]
    print(names.count("wism-runtime"))
    fake.pause(False)
    await (await connecting).close()

asyncio.run(main())
"""


@pytest.mark.skipif(not os.path.isdir("/proc/self/task"), reason="needs Linux /proc")
def test_wism_runs_on_two_worker_threads() -> None:
    # in a fresh process, which has no blocking threads yet
    out = subprocess.run(
        [sys.executable, "-c", THREADS], capture_output=True, text=True, check=True
    )
    assert out.stdout.strip() == "2"


# Identities


async def test_identities_hold_the_serial_number_and_the_mac_address() -> None:
    fake = FakeGateway.reference(
        password=PASSWORD, serial_number="FAKE00000001", mac_address="02:00:00:00:00:01"
    )
    gw = await connect(fake)
    identities = gw.info.identities
    await gw.close()
    assert len(identities) == 2
    assert identities[0] == gw.info.identity

    by_mac = FakeGateway.reference(
        password=PASSWORD, serial_number=None, mac_address="02:00:00:00:00:01"
    )
    gw = await connect(by_mac)
    assert gw.info.identities == [gw.info.identity]
    assert gw.info.identity == identities[1]
    await gw.close()


async def test_a_serial_number_that_is_the_mac_address_gives_one_identity() -> None:
    fake = FakeGateway.reference(
        password=PASSWORD, serial_number="020000000001", mac_address="02:00:00:00:00:01"
    )
    gw = await connect(fake)
    assert gw.info.identities == [gw.info.identity]
    await gw.close()


async def test_a_firmware_update_that_adds_a_serial_number_keeps_an_identity() -> None:
    """`identity` changes then, but the MAC address's id stays among the identities."""
    fake = FakeGateway.reference(
        password=PASSWORD, serial_number=None, mac_address="02:00:00:00:00:01"
    )
    gw = await connect(fake)
    before = gw.info.identity
    await gw.close()
    fake.set_identity(serial_number="FAKE00000009", mac_address="02:00:00:00:00:01")
    gw = await connect(fake)
    assert gw.info.identity != before
    assert before in gw.info.identities
    await gw.close()


async def test_a_reconnect_accepts_any_known_identity(
    fake: FakeGateway, catalog: wism.Catalog
) -> None:
    gw, _ = await started(fake, catalog)
    changes = gw.changes()
    await anext(changes)
    # Same MAC address, other serial number: still this gateway.
    fake.set_identity(serial_number="FAKE00000009", mac_address="02:00:00:00:00:01")
    fake.disconnect()
    while gw.online:
        await asyncio.wait_for(anext(changes), 5)
    while not gw.online:
        await asyncio.wait_for(anext(changes), 5)
    assert fake.stats()["logons"] == 2
    await gw.close()


# Another installation after a reconnect


async def test_a_module_missing_after_a_reconnect_ends_the_changes(
    fake: FakeGateway, catalog: wism.Catalog
) -> None:
    gw, _ = await started(fake, catalog)
    changes = gw.changes()
    await anext(changes)
    fake.remove_bus_device(0x51)
    fake.disconnect()
    with pytest.raises(wism.InstallationChanged):
        async for _ in changes:
            pass
    assert not gw.online
    await gw.close()
    await eventually(lambda: fake.stats()["open"] == 0)


async def test_a_new_module_after_a_reconnect_ends_the_changes(
    catalog: wism.Catalog,
) -> None:
    fake = FakeGateway.reference(password=PASSWORD)
    fake.remove_bus_device(0x51)
    gw, installation = await started(fake, catalog)
    assert "mm_1" not in {d.slug for d in installation.devices}
    changes = gw.changes()
    await anext(changes)
    fake.add_bus_device(
        bus_address=0x51, device_id=0x14, software_version=0x02, software_revision=0x08, config=0x10
    )
    fake.disconnect()
    with pytest.raises(wism.InstallationChanged):
        async for _ in changes:
            pass
    await gw.close()


async def test_the_same_installation_after_a_reconnect_goes_on(
    fake: FakeGateway, catalog: wism.Catalog
) -> None:
    gw, _ = await started(fake, catalog)
    changes = gw.changes()
    await anext(changes)
    fake.disconnect()
    while gw.online:
        await asyncio.wait_for(anext(changes), 5)
    while not gw.online:
        await asyncio.wait_for(anext(changes), 5)
    await gw.close()


async def test_the_gateway_certificate_is_verified_by_default(
    gateway_like_server: ssl.SSLContext,
) -> None:
    server = await asyncio.start_server(
        lambda _r, w: w.close(), "127.0.0.1", 0, ssl=gateway_like_server
    )
    port = server.sockets[0].getsockname()[1]
    async with server:
        with pytest.raises(wism.TlsError, match="not trusted") as err:
            await wism.Gateway.connect("127.0.0.1", PASSWORD, port=port, timeout=5)
    assert err.value.retry_after == 30.0


async def test_verifying_the_gateway_certificate_can_be_turned_off(
    gateway_like_server: ssl.SSLContext,
) -> None:
    server = await asyncio.start_server(
        lambda _r, w: w.close(), "127.0.0.1", 0, ssl=gateway_like_server
    )
    port = server.sockets[0].getsockname()[1]
    async with server:
        # The handshake passes; the server hangs up before the logon.
        with pytest.raises(wism.WismError) as err:
            await wism.Gateway.connect(
                "127.0.0.1", PASSWORD, port=port, timeout=5, verify_certificate=False
            )
    assert not isinstance(err.value, wism.TlsError), err.value
