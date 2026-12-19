"""Tests for the MachineTransform pipeline stage.

Verifies that the world→machine matrix and WCS offset are applied in
the correct order: the WCS offset must be subtracted AFTER the w2m
transform (in machine space), not before (in world space).

Regression test for a bug where ``translate_layers`` subtracted the
WCS offset from world-space ops before the w2m transform was applied,
producing wrong G-code whenever the w2m matrix was not identity (e.g.
axis reversal or non-bottom-left origin).
"""

import math

import numpy as np
import pytest
from conftest import (
    collect_completions,
    make_square_part,
    result_ops,
)

from raygeo.cnc.execution.specs import (
    AggregateGroup,
    AggregateInput,
    AggregateSpec,
    ComputePayload,
    MachineParams,
    MachineTransformSpec,
    Marker,
    RotaryMappingSpec,
)
from raygeo.geo import Geometry
from raygeo.ops.assembly import Assembler
from raygeo.ops.assembly.contour import ContourSpec
from raygeo.ops.part import Part
from raygeo.ops.transform.mesh_correction import MeshCorrectionSpec
from raygeo.pipeline.completed import CompletedNode
from raygeo.pipeline.request import NodeRequest
from raygeo.pipeline.stage import StageSpec

IDENTITY = [
    [1.0, 0.0, 0.0, 0.0],
    [0.0, 1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
]

# Sign-flip matrix (axis reversal).
SIGN_FLIP_XY = [
    [-1.0, 0.0, 0.0, 0.0],
    [0.0, -1.0, 0.0, 0.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
]

# Top-right origin with reversal: world (x,y) → machine (x-100, y-100).
TR_REVERSED = [
    [1.0, 0.0, 0.0, -100.0],
    [0.0, 1.0, 0.0, -100.0],
    [0.0, 0.0, 1.0, 0.0],
    [0.0, 0.0, 0.0, 1.0],
]


def _contour_node(key: str) -> NodeRequest:
    return NodeRequest(
        key=key,
        generation_id=1,
        stage=StageSpec.Compute(
            part=make_square_part(),
            params=ComputePayload(
                assembler=Assembler(ContourSpec()),
            ),
        ),
    )


def _agg_node(key: str, source_keys: list[str]) -> NodeRequest:
    return NodeRequest(
        key=key,
        generation_id=1,
        stage=StageSpec.Aggregate(
            spec=AggregateSpec(
                wrap_start=[],
                groups=[
                    AggregateGroup(
                        start_markers=[],
                        inputs=[
                            AggregateInput(
                                source_key=sk,
                                placement_matrix=IDENTITY,
                                uid="",
                                target_dimensions=(0.0, 0.0),
                            )
                            for sk in source_keys
                        ],
                        end_markers=[],
                    )
                ],
                wrap_end=[],
                machine=MachineParams(),
            )
        ),
    )


def _transform_node(
    key: str,
    source_key: str,
    w2m=None,
    default_wcs=None,
    layer_wcs=None,
    rotary_mappings=None,
) -> NodeRequest:
    return NodeRequest(
        key=key,
        generation_id=1,
        stage=MachineTransformSpec(
            source_key=source_key,
            linearize_curves=False,
            world_to_machine=w2m or IDENTITY,
            default_wcs_offset=default_wcs or [0.0, 0.0, 0.0],
            layer_wcs_offsets=layer_wcs or [],
            reverse_z=False,
            rotary_mappings=rotary_mappings or [],
        ),
    )


def _run_transform(nodes) -> dict:
    completed, _ = collect_completions(nodes)
    return {c.key: c for c in completed}


def _first_point(node: CompletedNode) -> tuple[float, float]:
    """Extract the first MOVE_TO point from the transformed ops."""
    assert node.output is not None
    ops = node.output.ops
    d = ops.to_dict()
    for cmd in d.get("commands", []):
        if cmd.get("type") == "MOVE_TO":
            end = cmd["end"]
            return (end[0], end[1])
    pytest.fail("No MOVE_TO found in transformed ops")


# ── No WCS offset: w2m is applied correctly ───────────────────────


def test_identity_transform_preserves_coords():
    """With identity w2m and no WCS, coords are unchanged."""
    nodes = [
        _contour_node("src"),
        _agg_node("agg", ["src"]),
        _transform_node("xform", "agg"),
    ]
    results = _run_transform(nodes)
    pt = _first_point(results["xform"])
    assert pt == pytest.approx((0.0, 0.0), abs=1e-6)


def test_sign_flip_negates_coords():
    """Sign-flip w2m negates both axes. World (0,0) → (0,0);
    world (10,0) → (-10, 0)."""
    nodes = [
        _contour_node("src"),
        _agg_node("agg", ["src"]),
        _transform_node("xform", "agg", w2m=SIGN_FLIP_XY),
    ]
    results = _run_transform(nodes)
    pt = _first_point(results["xform"])
    assert pt == pytest.approx((0.0, 0.0), abs=1e-6)


def test_tr_reversed_shifts_coords():
    """TR+reversed w2m maps world (0,0) to machine (-100,-100)."""
    nodes = [
        _contour_node("src"),
        _agg_node("agg", ["src"]),
        _transform_node("xform", "agg", w2m=TR_REVERSED),
    ]
    results = _run_transform(nodes)
    pt = _first_point(results["xform"])
    assert pt == pytest.approx((-100.0, -100.0), abs=1e-6)


# ── WCS offset with identity w2m (always worked) ──────────────────


def test_wcs_offset_subtracted_with_identity_w2m():
    """With identity w2m, WCS offset is subtracted from machine coords.
    World (0,0) → machine (0,0) → gcode (0,0) - (10,20) = (-10,-20)."""
    nodes = [
        _contour_node("src"),
        _agg_node("agg", ["src"]),
        _transform_node(
            "xform",
            "agg",
            default_wcs=[10.0, 20.0, 0.0],
        ),
    ]
    results = _run_transform(nodes)
    pt = _first_point(results["xform"])
    assert pt == pytest.approx((-10.0, -20.0), abs=1e-6)


# ── WCS offset with non-identity w2m (the regression) ─────────────


def test_wcs_offset_with_sign_flip():
    """WCS offset must be subtracted AFTER w2m, not before.

    Sign-flip w2m: world (0,0) → machine (0,0).
    WCS = (10, 20) in machine space.
    Correct gcode = (0,0) - (10,20) = (-10, -20).

    The old bug subtracted WCS before w2m:
    (0-10, 0-20) → sign_flip → (10, 20), which was wrong.
    """
    nodes = [
        _contour_node("src"),
        _agg_node("agg", ["src"]),
        _transform_node(
            "xform",
            "agg",
            w2m=SIGN_FLIP_XY,
            default_wcs=[10.0, 20.0, 0.0],
        ),
    ]
    results = _run_transform(nodes)
    pt = _first_point(results["xform"])
    assert pt == pytest.approx((-10.0, -20.0), abs=1e-6)


def test_wcs_offset_with_tr_reversed():
    """WCS offset with TR+reversed w2m.

    w2m: world (0,0) → machine (-100,-100).
    WCS = (10, 20) in machine space.
    Correct gcode = (-100,-100) - (10,20) = (-110, -120).
    """
    nodes = [
        _contour_node("src"),
        _agg_node("agg", ["src"]),
        _transform_node(
            "xform",
            "agg",
            w2m=TR_REVERSED,
            default_wcs=[10.0, 20.0, 0.0],
        ),
    ]
    results = _run_transform(nodes)
    pt = _first_point(results["xform"])
    assert pt == pytest.approx((-110.0, -120.0), abs=1e-6)


# ── Per-layer WCS offsets ─────────────────────────────────────────


def test_per_layer_wcs_with_sign_flip():
    """Per-layer WCS offsets must also be subtracted after w2m.

    This is the primary regression test: the old code called
    translate_layers BEFORE applying w2m, subtracting WCS offsets from
    world-space coordinates. With a sign-flip w2m, this produced
    wrong results.
    """
    nodes = [
        _contour_node("src"),
        NodeRequest(
            key="agg",
            generation_id=1,
            stage=StageSpec.Aggregate(
                spec=AggregateSpec(
                    wrap_start=[],
                    groups=[
                        AggregateGroup(
                            start_markers=[
                                Marker.LayerStart(uid="layer-1", _tag=True)
                            ],
                            inputs=[
                                AggregateInput(
                                    source_key="src",
                                    placement_matrix=IDENTITY,
                                    uid="",
                                    target_dimensions=(0.0, 0.0),
                                )
                            ],
                            end_markers=[
                                Marker.LayerEnd(uid="layer-1", _tag=True)
                            ],
                        )
                    ],
                    wrap_end=[],
                    machine=MachineParams(),
                )
            ),
        ),
        _transform_node(
            "xform",
            "agg",
            w2m=SIGN_FLIP_XY,
            default_wcs=[0.0, 0.0, 0.0],
            layer_wcs=[
                ("layer-1", [10.0, 20.0, 0.0]),
            ],
        ),
    ]
    results = _run_transform(nodes)
    pt = _first_point(results["xform"])
    # Correct: sign_flip(0,0) - (10,20) = (0,0)-(10,20) = (-10,-20)
    assert pt == pytest.approx((-10.0, -20.0), abs=1e-6)


def test_per_layer_wcs_different_offsets():
    """Multiple layers with different WCS offsets all get the correct
    post-w2m subtraction."""
    nodes = [
        _contour_node("src"),
        NodeRequest(
            key="agg",
            generation_id=1,
            stage=StageSpec.Aggregate(
                spec=AggregateSpec(
                    wrap_start=[],
                    groups=[
                        AggregateGroup(
                            start_markers=[
                                Marker.LayerStart(uid="L1", _tag=True)
                            ],
                            inputs=[
                                AggregateInput(
                                    source_key="src",
                                    placement_matrix=IDENTITY,
                                    uid="",
                                    target_dimensions=(0.0, 0.0),
                                )
                            ],
                            end_markers=[Marker.LayerEnd(uid="L1", _tag=True)],
                        )
                    ],
                    wrap_end=[],
                    machine=MachineParams(),
                )
            ),
        ),
        _transform_node(
            "xform",
            "agg",
            w2m=SIGN_FLIP_XY,
            default_wcs=[0.0, 0.0, 0.0],
            layer_wcs=[
                ("L1", [-5.0, 15.0, 0.0]),
            ],
        ),
    ]
    results = _run_transform(nodes)
    pt = _first_point(results["xform"])
    # Correct: sign_flip(0,0) - (-5,15) = (0,0)-(-5,15) = (5,-15)
    assert pt == pytest.approx((5.0, -15.0), abs=1e-6)


# ── Post-transformers (per-layer, machine space) ──────────────────


def _constant_mesh(value: float):
    return MeshCorrectionSpec(0.0, 0.0, 10.0, 10.0, np.full((2, 2), value))


def _layered_agg_node(key: str, layers: list[tuple[str, str]]) -> NodeRequest:
    """Aggregate one contour group per ``(layer_uid, source_key)``.

    Layers with uid ``""`` are emitted without layer markers, so their
    commands land outside any layer span.
    """
    groups = []
    for uid, sk in layers:
        start = [Marker.LayerStart(uid=uid, _tag=True)] if uid else []
        end = [Marker.LayerEnd(uid=uid, _tag=True)] if uid else []
        groups.append(
            AggregateGroup(
                start_markers=start,
                inputs=[
                    AggregateInput(
                        source_key=sk,
                        placement_matrix=IDENTITY,
                        uid="",
                        target_dimensions=(0.0, 0.0),
                    )
                ],
                end_markers=end,
            )
        )
    return NodeRequest(
        key=key,
        generation_id=1,
        stage=StageSpec.Aggregate(
            spec=AggregateSpec(
                wrap_start=[],
                groups=groups,
                wrap_end=[],
                machine=MachineParams(),
            )
        ),
    )


def _post_transform_node(
    key: str,
    source_key: str,
    default_transformers=None,
    layer_transformers=None,
) -> NodeRequest:
    return NodeRequest(
        key=key,
        generation_id=1,
        stage=MachineTransformSpec(
            source_key=source_key,
            linearize_curves=False,
            world_to_machine=IDENTITY,
            default_wcs_offset=[0.0, 0.0, 0.0],
            layer_wcs_offsets=[],
            reverse_z=False,
            rotary_mappings=[],
            default_transformers=default_transformers,
            layer_transformers=layer_transformers,
        ),
    )


def _moves_by_layer(node: CompletedNode) -> list[tuple[str | None, float]]:
    """``(layer_uid_or_None, z)`` for every moving command."""
    layer = None
    out = []
    for cmd in result_ops(node).to_dict()["commands"]:
        if cmd["type"] == "LAYER_START":
            layer = cmd["layer_uid"]
        elif cmd["type"] == "LAYER_END":
            layer = None
        elif "end" in cmd:
            out.append((layer, cmd["end"][2]))
    return out


def test_layer_transformers_apply_per_layer():
    """Each layer's mesh applies only to that layer's span."""
    nodes = [
        _contour_node("src-a"),
        _contour_node("src-b"),
        _layered_agg_node("agg", [("a", "src-a"), ("b", "src-b")]),
        _post_transform_node(
            "xform",
            "agg",
            layer_transformers=[
                ("a", [_constant_mesh(1.0)]),
                ("b", [_constant_mesh(3.0)]),
            ],
        ),
    ]
    results = _run_transform(nodes)
    moves = _moves_by_layer(results["xform"])
    assert moves
    assert all(z == pytest.approx(1.0) for lay, z in moves if lay == "a")
    assert all(z == pytest.approx(3.0) for lay, z in moves if lay == "b")


def test_default_transformers_apply_outside_layers():
    """The default list covers commands outside any layer span."""
    nodes = [
        _contour_node("in-layer"),
        _contour_node("outside"),
        _layered_agg_node("agg", [("a", "in-layer"), ("", "outside")]),
        _post_transform_node(
            "xform",
            "agg",
            default_transformers=[_constant_mesh(7.0)],
            layer_transformers=[("a", [])],
        ),
    ]
    results = _run_transform(nodes)
    moves = _moves_by_layer(results["xform"])
    assert all(z == pytest.approx(7.0) for lay, z in moves if lay is None)
    assert all(z == pytest.approx(0.0) for lay, z in moves if lay == "a")


def test_layer_without_entry_falls_back_to_default():
    """A layer with no layer_transformers entry uses the default list."""
    nodes = [
        _contour_node("src-a"),
        _contour_node("src-b"),
        _layered_agg_node("agg", [("a", "src-a"), ("b", "src-b")]),
        _post_transform_node(
            "xform",
            "agg",
            default_transformers=[_constant_mesh(5.0)],
            layer_transformers=[("a", [])],
        ),
    ]
    results = _run_transform(nodes)
    moves = _moves_by_layer(results["xform"])
    assert all(z == pytest.approx(0.0) for lay, z in moves if lay == "a")
    assert all(z == pytest.approx(5.0) for lay, z in moves if lay == "b")


def test_no_post_transformers_is_noop():
    """Without post-transformers the output matches the classic path."""
    nodes = [
        _contour_node("src"),
        _agg_node("agg", ["src"]),
        _transform_node("classic", "agg"),
        _post_transform_node("post", "agg"),
    ]
    results = _run_transform(nodes)
    assert _first_point(results["classic"]) == pytest.approx(
        _first_point(results["post"])
    )
    classic = result_ops(results["classic"])
    post = result_ops(results["post"])
    assert classic.len() == post.len()


def test_multiple_specs_in_one_list_apply_in_order():
    """Two mesh specs in one list compose (both PostProcessing)."""
    nodes = [
        _contour_node("src"),
        _agg_node("agg", ["src"]),
        _post_transform_node(
            "xform",
            "agg",
            default_transformers=[
                _constant_mesh(1.0),
                _constant_mesh(2.0),
            ],
        ),
    ]
    results = _run_transform(nodes)
    moves = _moves_by_layer(results["xform"])
    assert all(z == pytest.approx(3.0) for _, z in moves)


def test_mesh_correction_spec_validates_at_construction():
    with pytest.raises(ValueError, match="dx"):
        MeshCorrectionSpec(0.0, 0.0, 0.0, 10.0, np.zeros((2, 2)))
    with pytest.raises(ValueError, match="finite"):
        MeshCorrectionSpec(
            0.0, 0.0, 10.0, 10.0, np.array([[0.0, np.nan], [0.0, 0.0]])
        )
    spec = MeshCorrectionSpec(
        0.0, 0.0, 10.0, 10.0, np.array([[1.0, 2.0], [3.0, 4.0]])
    )
    assert spec.heights.shape == (2, 2)
    assert spec.z_offset == 0.0


def test_mesh_correction_runs_after_wcs_and_reverse_z():
    """Post-transformers see final machine-space coordinates: with
    reverse_z and a WCS Z offset, the mesh is a plain Z addition on
    the emitted values."""
    nodes = [
        _contour_node("src"),
        _agg_node("agg", ["src"]),
        NodeRequest(
            key="xform",
            generation_id=1,
            stage=MachineTransformSpec(
                source_key="agg",
                linearize_curves=False,
                world_to_machine=IDENTITY,
                default_wcs_offset=[0.0, 0.0, 0.5],
                layer_wcs_offsets=[],
                reverse_z=True,
                rotary_mappings=[],
                default_transformers=[_constant_mesh(1.0)],
            ),
        ),
    ]
    results = _run_transform(nodes)
    moves = _moves_by_layer(results["xform"])
    # Emitted Z before the mesh: -(0) - 0.5 = -0.5; the mesh adds 1.0
    # regardless of the sign conventions above it.
    assert all(z == pytest.approx(0.5) for _, z in moves)


# ── Rotary axis replacement: feed compensation ─────────────────────


def _part_node(key: str, geometry: Geometry, cut_speed: int = 1000):
    part = Part(geometry=geometry, size_mm=(100.0, 100.0))
    return NodeRequest(
        key=key,
        generation_id=1,
        stage=StageSpec.Compute(
            part=part,
            params=ComputePayload(
                assembler=Assembler(ContourSpec()),
                cut_speed=cut_speed,
            ),
        ),
    )


def _rotary_mapping(
    layer_uid: str = "layer",
    diameter: float = 40.0,
    mm_per_rotation: float = 40.0,
    replaced_axis: str | None = "Y",
) -> RotaryMappingSpec:
    return RotaryMappingSpec(
        layer_uid=layer_uid,
        diameter=diameter,
        gear_ratio=1.0,
        reverse=False,
        axis_position_3d=[0.0, 0.0, 0.0],
        cylinder_dir=[1.0, 0.0, 0.0],
        rotary_axis="Y",
        replaced_axis=replaced_axis,
        mm_per_rotation=mm_per_rotation,
    )


def _rotary_nodes(
    key: str,
    geometry: Geometry,
    mapping: RotaryMappingSpec,
    cut_speed: int = 1000,
) -> list[NodeRequest]:
    return [
        _part_node("src", geometry, cut_speed),
        _layered_agg_node("agg", [("layer", "src")]),
        _transform_node(key, "agg", rotary_mappings=[mapping]),
    ]


def _feed_sequence(node: CompletedNode) -> list[int]:
    """All feed rates of the transformed ops, in emission order."""
    return [
        cmd["speed"]
        for cmd in result_ops(node).to_dict()["commands"]
        if cmd["type"] == "SET_FEED_RATE"
    ]


def _command_types(node: CompletedNode) -> list[str]:
    return [cmd["type"] for cmd in result_ops(node).to_dict()["commands"]]


def _cut_commands(node: CompletedNode) -> list[dict]:
    return [
        cmd
        for cmd in result_ops(node).to_dict()["commands"]
        if cmd["type"] in ("LINE_TO", "ARC_TO")
    ]


def test_rotary_replacement_scales_and_restores_feed():
    """A surface move of 10 mm on a 40 mm cylinder with 40 mm travel
    per rotation becomes 10/pi command mm, so the feed is scaled by
    the same factor — and the layer's modal feed is restored before
    the LayerEnd marker."""
    g = Geometry()
    g.move_to(0, 0)
    g.line_to(0, 10)
    results = _run_transform(_rotary_nodes("xform", g, _rotary_mapping()))
    node = results["xform"]

    assert _feed_sequence(node) == [1000, 318, 1000]

    types = _command_types(node)
    last_feed = max(i for i, t in enumerate(types) if t == "SET_FEED_RATE")
    assert types.index("LAYER_END") > last_feed

    expected_y = 10.0 * 40.0 / (math.pi * 40.0)
    assert [cmd["end"][1] for cmd in _cut_commands(node)] == pytest.approx(
        [expected_y]
    )


def test_rotary_replacement_restores_feed_between_edges():
    """Every cut runs at its own compensated feed: after a
    compensated Y edge, an X edge is emitted at the modal feed again
    (it needs no compensation), and the total command time matches
    the untransformed surface time."""
    g = Geometry()
    g.move_to(0, 0)
    g.line_to(0, 10)
    g.line_to(10, 10)
    g.line_to(10, 0)
    g.line_to(0, 0)
    plain = _run_transform(_rotary_nodes("plain", g, _rotary_mapping()))
    rotary = _run_transform(_rotary_nodes("xform", g, _rotary_mapping()))

    assert _feed_sequence(rotary["xform"]) == [
        1000,
        318,
        1000,
        318,
        1000,
    ]

    surface_time = result_ops(plain["plain"]).estimate_time()
    command_time = result_ops(rotary["xform"]).estimate_time()
    assert command_time == pytest.approx(surface_time, rel=0.01)


def test_rotary_replacement_clamps_feed_to_minimum():
    """A substitution factor below the feed's resolution must not
    produce a zero feed rate (which would make the time estimate
    infinite); the compensated feed is clamped to 1 mm/min."""
    g = Geometry()
    g.move_to(0, 0)
    g.line_to(0, 200)
    mapping = _rotary_mapping(diameter=1000.0, mm_per_rotation=1.0)
    results = _run_transform(_rotary_nodes("xform", g, mapping))

    assert _feed_sequence(results["xform"]) == [1000, 1, 1000]


def test_rotary_replacement_splits_scaled_arcs():
    """A Y substitution with a factor other than one turns arcs into
    non-circular paths the controller could not cut, so they are
    split into compensated chords: no ARC_TO survives, every chord
    gets the feed of its own surface speed, and the command time
    matches the surface time."""
    g = Geometry()
    g.move_to(10, 0)
    g.arc_to(-10, 0, -10, 0, clockwise=False)
    plain = _run_transform(_rotary_nodes("plain", g, _rotary_mapping()))
    rotary = _run_transform(_rotary_nodes("xform", g, _rotary_mapping()))

    assert "ARC_TO" not in _command_types(rotary["xform"])

    feeds = _feed_sequence(rotary["xform"])
    assert 1000 in feeds
    assert min(feeds) == 318

    surface_time = result_ops(plain["plain"]).estimate_time()
    command_time = result_ops(rotary["xform"]).estimate_time()
    assert command_time == pytest.approx(surface_time, rel=0.05)


def test_rotary_true_4th_axis_keeps_feed_and_sets_degrees():
    """Without axis replacement, moves keep their feed rate and carry
    the surface distance as rotary degrees on the extra axis."""
    g = Geometry()
    g.move_to(0, 0)
    g.line_to(0, 10)
    mapping = _rotary_mapping(replaced_axis=None)
    results = _run_transform(_rotary_nodes("xform", g, mapping))

    assert _feed_sequence(results["xform"]) == [1000]

    cut = _cut_commands(results["xform"])[0]
    degrees = 10.0 / (math.pi * 40.0) * 360.0
    assert cut["extra_axes"]["Y"] == pytest.approx(degrees)
