"""Tests for the ``operates_on`` contour selection."""

from typing import Any, cast

import pytest

from raygeo.geo import Geometry
from raygeo.ops.assembly.contour import (
    ContourSelection,
    ContourSpec,
    contour,
)
from raygeo.ops.part import Part


def _mixed_part() -> Part:
    """Return a part with an outer solid, a hole, an island, and an open path.

    The three nested closed contours exercise even-odd classification:
    the outer square (depth 0), the hole (depth 1), and the island
    inside the hole (depth 2). The open line lies outside all of them.
    """
    outer = Geometry.from_points([(0, 0), (30, 0), (30, 30), (0, 30)])
    hole = Geometry.from_points([(5, 5), (25, 5), (25, 25), (5, 25)])
    island = Geometry.from_points([(10, 10), (20, 10), (20, 20), (10, 20)])
    geo = Geometry()
    for contour_geo in (outer, hole, island):
        geo.extend(contour_geo)
    geo.move_to(40, 40)
    geo.line_to(50, 50)
    return Part(geometry=geo, size_mm=(50.0, 50.0))


def _contours(part: Part, **kwargs) -> list[Geometry]:
    result = contour(part, **kwargs)
    return result.ops.to_geometry().split_into_contours()


def _areas(contours: list[Geometry]) -> list[float]:
    return sorted(abs(c.area()) for c in contours)


def test_operates_on_defaults_to_all():
    part = _mixed_part()
    default = _contours(part)
    explicit = _contours(part, operates_on=ContourSelection.ALL)

    assert len(default) == 4
    assert len(default) == len(explicit)
    assert _areas(default) == pytest.approx(_areas(explicit))


def test_contour_spec_carries_operates_on():
    spec = ContourSpec(operates_on=ContourSelection.NESTED)
    assert spec.operates_on == ContourSelection.NESTED


def test_operates_on_outermost_keeps_only_outer_solids():
    contours = _contours(_mixed_part(), operates_on=ContourSelection.OUTERMOST)

    assert len(contours) == 2
    assert all(c.is_closed() for c in contours)
    assert _areas(contours) == pytest.approx([100.0, 900.0])


def test_operates_on_nested_keeps_only_holes():
    contours = _contours(_mixed_part(), operates_on=ContourSelection.NESTED)

    assert len(contours) == 1
    assert contours[0].is_closed()
    assert abs(contours[0].area()) == pytest.approx(400.0)


def test_operates_on_open_keeps_only_open_paths():
    contours = _contours(_mixed_part(), operates_on=ContourSelection.OPEN)

    assert len(contours) == 1
    assert not contours[0].is_closed()


def test_operates_on_outermost_and_nested_keeps_all_closed():
    selection = ContourSelection.OUTERMOST | ContourSelection.NESTED
    contours = _contours(_mixed_part(), operates_on=selection)

    assert len(contours) == 3
    assert all(c.is_closed() for c in contours)
    assert _areas(contours) == pytest.approx([100.0, 400.0, 900.0])


def test_operates_on_outermost_and_open_keeps_non_nested():
    selection = ContourSelection.OUTERMOST | ContourSelection.OPEN
    contours = _contours(_mixed_part(), operates_on=selection)

    closed = [c for c in contours if c.is_closed()]
    open_contours = [c for c in contours if not c.is_closed()]
    assert _areas(closed) == pytest.approx([100.0, 900.0])
    assert len(open_contours) == 1


def test_operates_on_rejects_strings():
    with pytest.raises(TypeError):
        contour(_mixed_part(), operates_on=cast(Any, "everything"))


def test_operates_on_remove_inner_matches_outer_and_open():
    legacy = _contours(_mixed_part(), remove_inner=True)
    selection = ContourSelection.OUTERMOST | ContourSelection.OPEN
    explicit = _contours(_mixed_part(), operates_on=selection)

    assert _areas(legacy) == pytest.approx(_areas(explicit))
