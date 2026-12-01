import math

import pytest

from raygeo.geo.shape.polygon import (
    get_polygon_area,
    is_point_inside_polygon,
)
from raygeo.ops import Ops
from raygeo.ops.state import AirAssistMode
from raygeo.ops.types import CommandCategory, CommandType


@pytest.fixture
def sample_ops():
    ops = Ops()
    ops.move_to(0, 0)
    ops.line_to(10, 10)
    ops.set_power(0.5)
    ops.set_air_assist(AirAssistMode.ON)
    return ops


@pytest.fixture
def empty_ops():
    return Ops()


def test_get_frame(sample_ops):
    frame = sample_ops.get_frame(power=1.0, feed_rate=500)
    assert (
        sum(
            1
            for i in range(frame.len())
            if frame.category(i) == CommandCategory.MOVING
            and frame.command_type(i) == CommandType.MOVE_TO
        )
        == 1
    )
    assert (
        sum(
            1
            for i in range(frame.len())
            if frame.category(i) == CommandCategory.MOVING
            and frame.command_type(i) == CommandType.LINE_TO
        )
        == 4
    )

    min_x, min_y, max_x, max_y = sample_ops.rect()

    expected_points = [
        (min_x, min_y, 0.0),
        (min_x, max_y, 0.0),
        (max_x, max_y, 0.0),
        (max_x, min_y, 0.0),
        (min_x, min_y, 0.0),
    ]

    frame_points = [
        frame.endpoint(i)
        for i in range(frame.len())
        if frame.category(i) == CommandCategory.MOVING
    ]
    assert frame_points == expected_points


def test_get_frame_empty(empty_ops):
    frame = empty_ops.get_frame()
    assert len(frame) == 0


def _triangle() -> Ops:
    ops = Ops()
    ops.move_to(0, 0)
    ops.set_power(0.8)
    ops.line_to(10, 0)
    ops.line_to(5, 8)
    ops.line_to(0, 0)
    return ops


def test_frame_outline_is_closed_hull():
    outline = _triangle().get_frame_outline()

    assert outline[0] == outline[-1]
    assert len(outline) == 4
    assert get_polygon_area(outline) > 40.0


def test_frame_outline_drops_inner_points():
    ops = Ops()
    ops.move_to(0, 0)
    ops.set_power(0.8)
    for x, y in [(10, 0), (10, 10), (0, 10), (0, 0)]:
        ops.line_to(x, y)
    ops.move_to(4, 4)
    ops.line_to(6, 6)

    outline = ops.get_frame_outline()

    assert len(outline) == 5
    assert is_point_inside_polygon((4, 4), outline)
    assert is_point_inside_polygon((6, 6), outline)


def test_frame_outline_ignores_travel_moves():
    ops = Ops()
    ops.move_to(100, 100)
    ops.move_to(0, 0)
    ops.set_power(0.8)
    ops.line_to(10, 0)
    ops.line_to(5, 8)

    outline = ops.get_frame_outline()

    assert max(x for x, _y in outline) < 11.0


def test_frame_outline_excludes_zero_power_by_default():
    ops = Ops()
    ops.move_to(10, 10)
    ops.set_power(0.8)
    ops.line_to(30, 10)
    ops.line_to(20, 20)
    ops.set_power(0.0)
    ops.line_to(40, 20)

    powered = ops.get_frame_outline()
    full = ops.get_frame_outline(include_zero_power=True)

    assert max(x for x, _y in powered) == pytest.approx(30.0, abs=1.0)
    assert max(x for x, _y in full) == pytest.approx(40.0, abs=1.0)


def test_frame_outline_respects_scanline_powered_span():
    ops = Ops()
    ops.move_to(0, 0)
    ops.set_power(0.5)
    ops.scan_to(100, 0, power_values=[0, 0, 10, 20, 30, 0, 0])
    ops.move_to(0, 10)
    ops.scan_to(100, 10, power_values=[0, 0, 10, 20, 30, 0, 0])

    powered = ops.get_frame_outline()
    full = ops.get_frame_outline(include_zero_power=True)

    assert max(x for x, _y in powered) < 75.0
    assert max(x for x, _y in full) > 99.0


def test_frame_outline_follows_arcs():
    ops = Ops()
    ops.move_to(10, 0)
    ops.set_power(0.8)
    ops.arc_to(-10, 0, -10, 0, clockwise=False)
    ops.arc_to(10, 0, 10, 0, clockwise=False)

    outline = ops.get_frame_outline()

    assert len(outline) > 8
    assert get_polygon_area(outline) == pytest.approx(math.pi * 100, rel=0.1)


def test_frame_outline_simplifies_curves():
    ops = Ops()
    ops.move_to(12, 0)
    ops.set_power(0.8)
    ops.arc_to(-12, 0, -12, 0, clockwise=False)
    ops.arc_to(12, 0, 12, 0, clockwise=False)

    outline = ops.get_frame_outline()

    assert len(outline) <= 40
    assert get_polygon_area(outline) == pytest.approx(math.pi * 144, rel=0.1)


def test_frame_outline_encloses_every_cut():
    ops = Ops()
    ops.move_to(12, 0)
    ops.set_power(0.8)
    ops.arc_to(-12, 0, -12, 0, clockwise=False)
    ops.arc_to(12, 0, 12, 0, clockwise=False)

    outline = ops.get_frame_outline()
    linear = ops.copy()
    linear.linearize_all()
    for i in range(linear.len()):
        if linear.is_cutting(i):
            x, y, _z = linear.endpoint(i)
            assert is_point_inside_polygon((x, y), outline)


def test_frame_outline_is_empty_without_power():
    ops = Ops()
    ops.move_to(0, 0)
    ops.line_to(10, 0)
    ops.line_to(5, 8)

    assert ops.get_frame_outline() == []
    assert ops.get_frame_outline(include_zero_power=True) != []


def test_frame_outline_is_empty_for_degenerate_cuts():
    ops = Ops()
    ops.move_to(0, 0)
    ops.set_power(0.8)
    ops.line_to(10, 0)

    assert ops.get_frame_outline() == []
