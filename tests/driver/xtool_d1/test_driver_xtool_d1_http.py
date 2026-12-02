"""HTTP response handling for the xTool WiFi API.

The firmware keeps the TCP connection open after a complete
response, even when the request asked for ``Connection: close``.
The client must therefore complete a response on its framing
(``Content-Length`` or chunked) instead of waiting for EOF; waiting
for EOF makes every request stall until the request timeout, which
presents as "connected, but every command times out".

The servers below emulate that behavior deterministically, without
depending on the firmware emulator's timing.
"""

import asyncio
import time

from xtool_d1_helpers import EventRecorder, make_session

from raygeo.driver.core import DriverEvent
from raygeo.driver.xtool_d1 import query_machine_type
from raygeo.driver.xtool_d1.emulator import MACHINE_TYPE, XtoolEmulator

BODY = b'{"result":"ok","type":"xTool D1Pro"}'


def _content_length_response(body=BODY):
    return (
        b"HTTP/1.1 200 OK\r\n"
        b"Content-Type: application/json\r\n"
        b"Content-Length: " + str(len(body)).encode() + b"\r\n"
        b"\r\n" + body
    )


def _chunked_response(body=BODY):
    first = body[:10]
    second = body[10:]
    payload = b"%x\r\n%s\r\n%x\r\n%s\r\n0\r\n\r\n" % (
        len(first),
        first,
        len(second),
        second,
    )
    return b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n" + payload


class KeepAliveServer:
    """Answer requests and leave the socket open afterwards.

    The handler writes *response* in the given *segments*, optionally
    pausing *delay* seconds between them, then waits for the client
    to close the connection.
    """

    def __init__(self, response, segments=1, delay=0.0):
        self._response = response
        self._segments = segments
        self._delay = delay
        self._server = None
        self.port = None

    async def start(self):
        self._server = await asyncio.start_server(self._handle, "127.0.0.1", 0)
        self.port = self._server.sockets[0].getsockname()[1]
        return self.port

    async def stop(self):
        assert self._server is not None
        self._server.close()
        await self._server.wait_closed()

    async def _handle(self, reader, writer):
        try:
            await reader.readuntil(b"\r\n\r\n")
            view = memoryview(self._response)
            size = max(1, len(view) // self._segments)
            for offset in range(0, len(view), size):
                writer.write(view[offset : offset + size])
                await writer.drain()
                if self._delay:
                    await asyncio.sleep(self._delay)
            # Keep the connection open, as the firmware does.
            await reader.read()
        except (ConnectionError, asyncio.IncompleteReadError):
            pass
        finally:
            writer.close()


class ClosingServer:
    """Answer one request with *response* and close the connection."""

    def __init__(self, response):
        self._response = response
        self._server = None
        self.port = None

    async def start(self):
        self._server = await asyncio.start_server(self._handle, "127.0.0.1", 0)
        self.port = self._server.sockets[0].getsockname()[1]
        return self.port

    async def stop(self):
        assert self._server is not None
        self._server.close()
        await self._server.wait_closed()

    async def _handle(self, reader, writer):
        try:
            await reader.readuntil(b"\r\n\r\n")
            writer.write(self._response)
            await writer.drain()
        except (ConnectionError, asyncio.IncompleteReadError):
            pass
        finally:
            writer.close()


async def _probe(server, timeout=2.0):
    return await query_machine_type("127.0.0.1", server.port, timeout)


class TestResponseFraming:
    async def test_content_length_body_without_eof(self):
        server = KeepAliveServer(_content_length_response())
        await server.start()
        try:
            start = time.monotonic()
            assert await _probe(server, timeout=2.0) == MACHINE_TYPE
            assert time.monotonic() - start < 1.5
        finally:
            await server.stop()

    async def test_chunked_body_without_eof(self):
        server = KeepAliveServer(_chunked_response())
        await server.start()
        try:
            assert await _probe(server, timeout=2.0) == MACHINE_TYPE
        finally:
            await server.stop()

    async def test_body_split_across_reads_without_eof(self):
        server = KeepAliveServer(
            _content_length_response(), segments=4, delay=0.02
        )
        await server.start()
        try:
            assert await _probe(server, timeout=2.0) == MACHINE_TYPE
        finally:
            await server.stop()

    async def test_eof_terminated_body(self):
        server = ClosingServer(b"HTTP/1.1 200 OK\r\n\r\n" + BODY)
        await server.start()
        try:
            assert await _probe(server, timeout=2.0) == MACHINE_TYPE
        finally:
            await server.stop()

    async def test_short_body_after_declared_length_is_accepted(self):
        # Some embedded firmware declares a length larger than the
        # body it sends; what arrived is used as-is.
        server = ClosingServer(
            b"HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\n" + BODY
        )
        await server.start()
        try:
            assert await _probe(server, timeout=2.0) == MACHINE_TYPE
        finally:
            await server.stop()


async def test_connect_works_against_keep_alive_firmware():
    """The full handshake must succeed when HTTP sockets stay open."""
    events = EventRecorder()
    emulator = XtoolEmulator(keep_http_open=True)
    http_port, ws_port = await emulator.start()
    session = make_session(
        events,
        config={"http_port": http_port, "ws_port": ws_port},
    )
    try:
        await session.connect()
        await events.wait_for(
            DriverEvent.ConnectionStatusChanged,
            lambda event: event.status == "CONNECTED",
        )
        raw_tx = [
            event.line
            for event in events.events
            if isinstance(event, DriverEvent.RawTx)
        ]
        raw_rx = [
            event.line
            for event in events.events
            if isinstance(event, DriverEvent.RawRx)
        ]
        assert any("/getmachinetype" in line for line in raw_tx)
        assert any(MACHINE_TYPE in line for line in raw_rx)
    finally:
        await session.disconnect()
        await emulator.stop()


async def test_response_timeout_names_the_endpoint():
    events = EventRecorder()
    # A server that accepts the connection but never answers.
    server = KeepAliveServer(b"")
    await server.start()
    session = make_session(
        events,
        config={
            "http_port": server.port,
            "ws_port": 1,
            "request_timeout": 0.3,
            "reconnect_delay": 5.0,
        },
    )
    try:
        await session.connect()
        event = await events.wait_for(
            DriverEvent.ConnectionStatusChanged,
            lambda event: event.status == "ERROR",
        )
        assert f"127.0.0.1:{server.port}" in event.message
        assert "no response from" in event.message
    finally:
        await session.disconnect()
        await server.stop()
