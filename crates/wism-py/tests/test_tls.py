"""The OpenSSL bundled in the extension: legacy PKCS#12 and the gateway's TLS settings."""

import asyncio
import shutil
import ssl
import subprocess
from pathlib import Path

import pytest
import wism


def test_reads_the_rc2_encrypted_client_certificate(legacy_pkcs12: bytes) -> None:
    assert wism.load_identity(legacy_pkcs12, "test") == "wism legacy test client"


def test_reports_a_wrong_certificate_password(legacy_pkcs12: bytes) -> None:
    with pytest.raises(wism.TlsError):
        wism.load_identity(legacy_pkcs12, "wrong")


def test_uses_its_own_openssl() -> None:
    assert wism.openssl_version().startswith("OpenSSL 3.")


async def test_connect_failures_raise_without_blocking_the_event_loop(legacy_pkcs12: bytes) -> None:
    accepted = asyncio.Event()

    async def hang_up(_reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        accepted.set()
        writer.close()

    server = await asyncio.start_server(hang_up, "127.0.0.1", 0)
    port = server.sockets[0].getsockname()[1]
    async with server:
        with pytest.raises(wism.TlsError):
            await wism.handshake("127.0.0.1", port, legacy_pkcs12, "test")
    # The server ran on the same loop while Rust waited for the handshake.
    assert accepted.is_set()


async def test_refused_connections_raise(legacy_pkcs12: bytes) -> None:
    server = await asyncio.start_server(lambda r, w: None, "127.0.0.1", 0)
    port = server.sockets[0].getsockname()[1]
    server.close()
    await server.wait_closed()
    with pytest.raises(wism.TlsError, match="connect"):
        await wism.handshake("127.0.0.1", port, legacy_pkcs12, "test")


@pytest.fixture
def gateway_like_server(tmp_path: Path) -> ssl.SSLContext:
    """A TLS 1.2 server that only offers static RSA with AES256-SHA256, like the gateways."""
    if shutil.which("openssl") is None:
        pytest.skip("openssl command not available")
    key, cert = tmp_path / "key.pem", tmp_path / "cert.pem"
    subprocess.run(
        [
            "openssl",
            "req",
            "-x509",
            "-newkey",
            "rsa:2048",
            "-nodes",
            "-days",
            "1",
            "-subj",
            "/CN=ism7.server",
            "-keyout",
            str(key),
            "-out",
            str(cert),
        ],
        check=True,
        capture_output=True,
    )
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.minimum_version = context.maximum_version = ssl.TLSVersion.TLSv1_2
    context.set_ciphers("AES256-SHA256:@SECLEVEL=0")
    context.load_cert_chain(cert, key)
    # The gateway checks the client certificate; this test only needs the cipher.
    context.verify_mode = ssl.CERT_NONE
    return context


async def test_negotiates_the_gateway_cipher(
    legacy_pkcs12: bytes, gateway_like_server: ssl.SSLContext
) -> None:
    async def serve(_reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        writer.close()

    server = await asyncio.start_server(serve, "127.0.0.1", 0, ssl=gateway_like_server)
    port = server.sockets[0].getsockname()[1]
    async with server:
        cipher = await wism.handshake("127.0.0.1", port, legacy_pkcs12, "test")
    assert cipher == "AES256-SHA256"


async def test_cancelling_does_not_drop_the_connection(legacy_pkcs12: bytes) -> None:
    """Home Assistant cancels awaits on timeouts and unloads; the connection must still be
    closed by wism itself (cleanly), not dropped mid-handshake by the cancellation."""
    connected: asyncio.Queue[tuple[asyncio.StreamReader, asyncio.StreamWriter]] = asyncio.Queue()

    async def silent(reader: asyncio.StreamReader, writer: asyncio.StreamWriter) -> None:
        await connected.put((reader, writer))

    server = await asyncio.start_server(silent, "127.0.0.1", 0)
    port = server.sockets[0].getsockname()[1]
    async with server:
        with pytest.raises(TimeoutError):
            await asyncio.wait_for(wism.handshake("127.0.0.1", port, legacy_pkcs12, "test"), 0.2)
        reader, writer = await asyncio.wait_for(connected.get(), 1)
        try:
            assert await asyncio.wait_for(reader.read(65536), 1)  # the client hello
            with pytest.raises(TimeoutError):
                # still open: no EOF while wism waits for the server hello
                await asyncio.wait_for(reader.read(65536), 0.3)
        finally:
            writer.close()
