"""Tests for mDNS network service scanning.

The browse runs in Rust (raygeo.driver.core.discovery), so the service
side is simulated with a real zeroconf announcement on the local
machine.
"""

import asyncio

import pytest

from raygeo.driver.core.discovery.mdns_scan import (
    MDNSService,
    normalize_service_type,
    scan_mdns_services,
)


def test_normalize_service_type():
    assert (
        normalize_service_type("_octoprint._tcp.local.") == "_octoprint._tcp"
    )
    assert normalize_service_type("_octoprint._tcp") == "_octoprint._tcp"
    assert normalize_service_type("_ruida._udp.local") == "_ruida._udp"
    assert normalize_service_type("local.") == ""
    assert normalize_service_type("") == ""


@pytest.mark.asyncio
async def test_scan_returns_resolved_services(announced_service):
    services = await scan_mdns_services(["_octoprint._tcp.local."])
    match = [s for s in services if s.name == announced_service.name]
    assert len(match) == 1
    service = match[0]
    assert isinstance(service, MDNSService)
    assert service.host == "192.168.1.42"
    assert service.port == 80
    assert service.server == announced_service.server
    assert service.service_type == "_octoprint._tcp"
    assert service.txt == {"path": "/", "version": "1.9.3"}


@pytest.mark.asyncio
async def test_scan_without_service_types_is_noop():
    assert await scan_mdns_services([]) == []
    assert await scan_mdns_services(["local."]) == []


@pytest.mark.asyncio
async def test_scan_cancellable_from_caller(announced_service):
    """A caller-side timeout cancels the await without blocking the
    caller's event loop (the browse itself runs off the loop)."""
    with pytest.raises(asyncio.TimeoutError):
        await asyncio.wait_for(
            scan_mdns_services(["_octoprint._tcp.local."], browse_window=5.0),
            timeout=0.05,
        )


@pytest.mark.asyncio
async def test_scan_does_not_block_caller_loop(announced_service):
    """The browse runs off the caller's event loop, so other asyncio
    work keeps making progress while the scan is in flight. This is
    the regression guard: the scanner must not attach to the app
    loop."""
    ticks = 0

    async def _ticker():
        nonlocal ticks
        for _ in range(5):
            await asyncio.sleep(0.02)
            ticks += 1

    await asyncio.gather(
        scan_mdns_services(["_octoprint._tcp.local."], browse_window=0.2),
        _ticker(),
    )
    assert ticks == 5


async def test_scan_accepts_set_of_service_types(announced_service):
    """The network channel hands the declared types over as a set;
    the scanner must accept any iterable, not just sequences."""
    services = await scan_mdns_services({"_octoprint._tcp"}, 2.0)
    assert any(s.name == announced_service.name for s in services)
