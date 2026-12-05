"""Shared fixtures for the driver tests: sessions driven against the
GRBL firmware emulator (raygeo.driver.grbl.emulator), and services
announced on the local network."""

import asyncio
import faulthandler
import os
import sys
import time
import uuid
from dataclasses import dataclass

import pytest

from raygeo.driver.core import DriverEvent
from raygeo.driver.core.transport import MockTransport
from raygeo.driver.grbl import GrblSerialDriver
from raygeo.driver.grbl.emulator import GrblEmulator


def _arm_freeze_watchdog():
    """Dump all thread stacks periodically when diagnosing a stall.

    Opt-in via ``RAYDRIVER_FREEZE_WATCHDOG=1``.  The dump runs on a
    C-level thread; when it fires while tokio workers are marshaling
    Python calls, it crashes the interpreter with an access violation
    on Windows.  It must not be armed during normal test runs.
    """

    if os.environ.get("RAYDRIVER_FREEZE_WATCHDOG") != "1":
        return
    faulthandler.dump_traceback_later(
        60, repeat=True, file=open("freeze-dump.txt", "w")
    )


if sys.platform == "win32":
    asyncio.set_event_loop_policy(asyncio.WindowsSelectorEventLoopPolicy())

_arm_freeze_watchdog()

FAST_TIMINGS = {
    "handshake_timeout": 2.0,
    "handshake_poll_interval": 0.02,
    "status_poll_interval": 0.05,
    "reconnect_delay": 0.2,
    "command_timeout": 2.0,
    "poll_response_interval": 0.01,
    "poll_response_attempts": 10,
    "safety_shutdown_delay": 0.02,
    # Generous stall margins: sandboxed CI runners can pause the
    # event loop for hundreds of milliseconds, and tripping a drain
    # timeout would run deadlock recovery (which resets the pending
    # queue) before a late ack arrives.
    "stall_timeout_default": 3.0,
    "stall_timeout_min": 1.0,
    "stall_timeout_max": 5.0,
}

DEFAULT_DIALECT = {
    "home_all": "$H",
    "home_axis": "$H{axis_letter}",
    "move_to": "$J=G90 G21 F{speed} X{x} Y{y}",
    "jog": "$J=G91 G21 F{speed}",
    "clear_alarm": "$X",
    "laser_on": "M4 S{power:.0f}",
    "laser_off": "M5",
    "focus_laser_on": "M3 S{power:.0f}",
    "tool_change": "T{tool_number}",
    "set_wcs_offset": "G10 L2 P{p_num} X{x} Y{y} Z{z}",
    "probe_cycle": "G38.2 {axis_letter}{max_travel} F{feed_rate}",
    "safety_off_commands": ["M5", "M9"],
}


class EventRecorder:
    def __init__(self):
        self.events = []

    def callback(self, event):
        self.events.append(event)

    def names(self):
        return [type(event).__name__ for event in self.events]

    async def wait_for(self, kind, pred=None, timeout=5.0):
        """Wait until an event of *kind* (a DriverEvent variant
        class) matching *pred* was recorded."""
        deadline = time.monotonic() + timeout
        while time.monotonic() < deadline:
            for event in self.events:
                if not isinstance(event, kind):
                    continue
                if pred is None or pred(event):
                    return event
            await asyncio.sleep(0.01)
        raise AssertionError(
            f"event {kind!r} not observed within {timeout:.1f}s; "
            f"got {self.names()}"
        )


def make_session(mock, events, config=None, dialect=None):
    config = {**FAST_TIMINGS, **(config or {})}
    return GrblSerialDriver.with_transport(
        mock,
        config=config,
        dialect={**DEFAULT_DIALECT, **(dialect or {})},
        event_callback=events.callback,
    )


async def wait_until(predicate, timeout=5.0, interval=0.01):
    """Poll *predicate* until it returns a truthy value."""
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        result = predicate()
        if result:
            return result
        await asyncio.sleep(interval)
    raise AssertionError(f"condition not met within {timeout:.1f}s")


@pytest.fixture
def events():
    return EventRecorder()


@pytest.fixture
def mock():
    return MockTransport()


async def start_device(mock, **kwargs):
    """Start an emulator task and return (emulator, task)."""
    emulator = GrblEmulator(mock, **kwargs)
    task = asyncio.ensure_future(emulator.run())
    return emulator, task


@pytest.fixture
async def rig(mock, events):
    """A connected session running against the firmware emulator.

    Yields ``(session, mock, emulator, events)`` with the handshake
    complete and the sent log cleared.
    """
    emulator, device_task = await start_device(mock)
    session = make_session(mock, events)
    await session.connect()
    await events.wait_for(
        DriverEvent.ConnectionStatusChanged,
        lambda event: event.status == "CONNECTED",
    )
    mock.clear_sent()
    events.events.clear()
    try:
        yield session, mock, emulator, events
    finally:
        await session.disconnect()
        device_task.cancel()
        try:
            await device_task
        except asyncio.CancelledError:
            pass


def sent_bytes(session_mock):
    return b"".join(session_mock.sent())


def server_port(server) -> int:
    """The port a just-started asyncio server is listening on."""
    sockets = server.sockets
    assert sockets, "server has no listening sockets"
    return sockets[0].getsockname()[1]


OCTOPRINT_TYPE = "_octoprint._tcp.local."


@dataclass(frozen=True)
class AnnouncedService:
    """What a test tells its announced service apart by."""

    # The instance name, as a browse reports it.
    name: str
    # The host name, without its trailing dot.
    server: str


@pytest.fixture
async def announced_service():
    """Announces an OctoPrint service on the local network.

    The announcement is real, so it reaches every mDNS listener around:
    other test processes, and whatever else announces on the network.
    Its instance name and its host name are therefore unique each time.

    A fixed instance name collides with the same test announcing in
    another worker. A fixed host name is shared by announcements that
    know nothing of each other, and withdrawing one of them flushes the
    host record from the caches of the listeners that still resolve it:
    a listener spares the record only while a service of its own still
    uses it.
    """
    zeroconf = pytest.importorskip("zeroconf")
    from zeroconf.asyncio import AsyncZeroconf

    suffix = uuid.uuid4().hex[:8]
    service = AnnouncedService(
        name=f"OctoPrint on test-{suffix}",
        server=f"octopi-{suffix}.local",
    )
    info = zeroconf.ServiceInfo(
        OCTOPRINT_TYPE,
        f"{service.name}.{OCTOPRINT_TYPE}",
        port=80,
        addresses=[b"\xc0\xa8\x01\x2a"],  # 192.168.1.42
        properties={b"path": b"/", b"version": b"1.9.3"},
        server=f"{service.server}.",
    )
    aiozc = AsyncZeroconf()
    await aiozc.async_register_service(info)
    try:
        yield service
    finally:
        await aiozc.async_unregister_service(info)
        await aiozc.async_close()
