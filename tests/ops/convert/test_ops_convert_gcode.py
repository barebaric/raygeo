"""Tests for the Rust G-code encoder (raygeo.ops.convert.GcodeSpec).

Each test builds an Ops sequence, encodes it through raygeo's
``Ops.encode(spec)`` path (the same one the pipeline drives), and
asserts on the emitted G-code text and op-map.
"""

import json
import struct

import numpy as np

from raygeo.ops import Ops
from raygeo.ops.axis import Axis
from raygeo.ops.convert import (
    EncodeOutput,
    Encoder,
    GcodeDialectSpec,
    GcodeSpec,
)
from raygeo.ops.state import (
    AirAssistMode,
    CoolantMode,
    PowerMode,
    SpindleDirection,
)

# ── Helpers ──────────────────────────────────────────────────────


def _ctx(**overrides) -> dict:
    defaults = dict(
        gcode_precision=3,
        max_travel_speed=6000.0,
        default_head_uid="h0",
        heads=[{"uid": "h0", "tool_number": 0, "max_power": 100.0}],
        active_wcs="",
        layer_wcs={},
        macros={},
        path_vars={},
        layer_path_vars={},
        workpiece_path_vars={},
    )
    defaults.update(overrides)
    return defaults


def _encode(ops, dialect=None, ctx=None):
    return ops.encode(
        Encoder(
            GcodeSpec(
                dialect=dialect or GcodeDialectSpec(),
                context_json=json.dumps(ctx or _ctx()),
            )
        )
    )


def _text(out: EncodeOutput) -> str:
    """The printable G-code text (None for non-machine-code variants)."""
    text = out.text
    assert text is not None
    return text


def _spans(out: EncodeOutput):
    """Op index -> (start, len) spans (None for other output variants)."""
    spans = out.op_to_machine_code
    assert spans is not None
    return spans


def _line_ops(out: EncodeOutput):
    """Line index -> op index (None for other output variants)."""
    line_ops = out.machine_code_to_op
    assert line_ops is not None
    return line_ops


# ── Coordinate formatting ───────────────────────────────────────


def test_format_coord_trailing_zeros_stripped():
    ops = Ops()
    ops.job_start()
    ops.move_to(1.500, 2.0, 3.100)
    ops.job_end()
    text = _text(_encode(ops))
    assert "X1.5" in text
    assert "Y2" in text
    assert "Z3.1" in text


def test_format_coord_near_zero_snapped():
    ops = Ops()
    ops.job_start()
    ops.move_to(1e-10, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops))
    assert "X0" in text


def test_format_precision_respected():
    ops = Ops()
    ops.job_start()
    ops.move_to(1.23456789, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops, GcodeDialectSpec(gcode_precision=2)))
    assert "X1.23" in text


# ── Omit unchanged coords ───────────────────────────────────────


def test_omit_unchanged_coords_enabled():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops))
    lines = [line for line in text.splitlines() if line.startswith("G1 X10")]
    assert len(lines) >= 1
    assert "Y" not in lines[0]


def test_omit_unchanged_coords_disabled():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops, GcodeDialectSpec(omit_unchanged_coords=False)))
    lines = [line for line in text.splitlines() if line.startswith("G1 X10")]
    assert any("Y0" in line for line in lines)


def test_none_changed_emits_at_least_x():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(5.0, 5.0, 0.0)
    ops.line_to(5.0, 5.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops))
    lines = [line for line in text.splitlines() if line.startswith("G1")]
    assert any("X5" in line for line in lines)


# ── Laser state machine ─────────────────────────────────────────


def test_laser_on_emitted_for_cut():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops))
    assert "M4 S100" in text


def test_laser_off_before_rapid():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.move_to(20.0, 0.0, 0.0)
    ops.line_to(30.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops))
    lines = text.splitlines()
    m5_idx = lines.index("M5")
    g0_idx = next(
        i for i, line in enumerate(lines) if line.startswith("G0 X20")
    )
    assert m5_idx < g0_idx


def test_zero_power_no_laser():
    ops = Ops()
    ops.job_start()
    ops.set_power(0.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(5.0, 5.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops))
    assert "M4 S0" not in text


def test_laser_off_at_job_end():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops))
    lines = text.splitlines()
    assert lines[-2] == "M5"
    assert lines[-1] == "M30"


# ── Power tracking ──────────────────────────────────────────────


def test_power_scales_by_head_max():
    ops = Ops()
    ops.job_start()
    ops.set_power(0.5)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    ctx = _ctx(heads=[{"uid": "h0", "tool_number": 0, "max_power": 200.0}])
    text = _text(_encode(ops, ctx=ctx))
    assert "M4 S100" in text


def test_redundant_power_suppressed():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(5.0, 0.0, 0.0)
    ops.set_power(1.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops))
    assert text.count("M4 S100") == 1


# ── Speed / modal feedrate ──────────────────────────────────────


def test_modal_speed_emitted():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(3000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops))
    assert "G1 F3000" in text


def test_modal_speed_suppressed_when_unchanged():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(3000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(5.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops))
    assert text.count("G1 F3000") == 1


def test_non_modal_always_emits_feed():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(3000)
    ops.set_rapid_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.move_to(20.0, 0.0, 0.0)
    ops.line_to(30.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops, GcodeDialectSpec(modal_feedrate=False)))
    g1_lines = [line for line in text.splitlines() if line.startswith("G1")]
    assert all("F3000" in line for line in g1_lines)


def test_g0_with_speed():
    ops = Ops()
    ops.job_start()
    ops.set_rapid_rate(5000)
    ops.move_to(10.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops, GcodeDialectSpec(can_g0_with_speed=True)))
    assert "F5000" in text


# ── Travel moves ────────────────────────────────────────────────


def test_rapid_move_basic():
    ops = Ops()
    ops.job_start()
    ops.move_to(10.0, 20.0, 30.0)
    ops.job_end()
    text = _text(_encode(ops))
    assert "G0 X10 Y20 Z30" in text


def test_noop_travel_omitted():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(10.0, 20.0, 0.0)
    ops.move_to(10.0, 20.0, 0.0)
    ops.line_to(30.0, 20.0, 0.0)
    ops.job_end()
    result = _encode(ops)
    lines = _text(result).splitlines()
    assert "G0 X10 Y20" in lines
    g0_lines = [line for line in lines if line.startswith("G0")]
    assert g0_lines == ["G0 X10 Y20"]


def test_initial_noop_travel_still_emitted():
    ops = Ops()
    ops.job_start()
    ops.move_to(0.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops))
    assert "G0 X0" in text


def test_noop_travel_keeps_laser_state_consistent():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.move_to(10.0, 0.0, 0.0)
    ops.line_to(20.0, 0.0, 0.0)
    ops.job_end()
    lines = _text(_encode(ops)).splitlines()
    assert lines.count("M4 S100") == 2
    m5_indices = [i for i, line in enumerate(lines) if line == "M5"]
    cut2_index = lines.index("G1 X20 F1000 S100")
    assert len(m5_indices) == 2
    assert m5_indices[0] < cut2_index < m5_indices[1]


def test_axis_only_travel_not_omitted():
    ops = Ops()
    ops.job_start()
    ops.move_to(10.0, 20.0, 0.0)
    ops.move_to(10.0, 20.0, 5.0)
    ops.job_end()
    text = _text(_encode(ops))
    assert "G0 Z5" in text


def test_noop_travel_op_map_is_empty():
    ops = Ops()
    ops.job_start()
    ops.move_to(10.0, 20.0, 0.0)
    ops.move_to(10.0, 20.0, 0.0)
    ops.job_end()
    result = _encode(ops)
    raw = _spans(result)
    spans = [struct.unpack_from("<II", raw, i) for i in range(0, len(raw), 8)]
    start, length = spans[2]
    assert length == 0
    assert start == spans[1][0] + spans[1][1]


# ── Cut moves ───────────────────────────────────────────────────


def test_line_to_basic():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 20.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops))
    assert "G1 X10 Y20 F1000" in text


# ── Arc moves ───────────────────────────────────────────────────


def test_arc_cw():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.arc_to(10.0, 10.0, 5.0, 0.0, clockwise=True)
    ops.job_end()
    text = _text(_encode(ops))
    assert "G2 X10 Y10 I5 J0" in text


def test_arc_ccw():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.arc_to(10.0, 10.0, 5.0, 0.0, clockwise=False)
    ops.job_end()
    text = _text(_encode(ops))
    assert "G3 X10 Y10 I5 J0" in text


# ── Bezier moves ────────────────────────────────────────────────


def test_bezier_with_g5_template():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.bezier_to(
        (3.0, 0.0, 0.0),
        (7.0, 10.0, 0.0),
        (10.0, 10.0, 0.0),
    )
    ops.job_end()
    d = GcodeDialectSpec(bezier_cubic="G5 X{x} Y{y} I{i} J{j} P{p} Q{q}")
    text = _text(_encode(ops, d))
    assert "G5" in text
    assert "X10" in text
    assert "Y10" in text


def test_bezier_empty_template_linearized():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.bezier_to(
        (3.0, 0.0, 0.0),
        (7.0, 10.0, 0.0),
        (10.0, 10.0, 0.0),
    )
    ops.job_end()
    text = _text(_encode(ops, GcodeDialectSpec(bezier_cubic="")))
    g1_lines = [line for line in text.splitlines() if line.startswith("G1")]
    assert len(g1_lines) > 1


# ── Dwell ───────────────────────────────────────────────────────


def test_dwell():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.dwell(500.0)
    ops.job_end()
    text = _text(_encode(ops))
    assert "G4 P0.500" in text


def test_dwell_empty_template():
    ops = Ops()
    ops.job_start()
    ops.dwell(100.0)
    ops.job_end()
    text = _text(_encode(ops, GcodeDialectSpec(dwell="")))
    assert "G4" not in text


# ── Custom machine-code lines ────────────────────────────────────


def test_custom_line_emitted_verbatim():
    ops = Ops()
    ops.job_start()
    ops.custom("M101 P5")
    ops.job_end()
    text = _text(_encode(ops))
    assert "M101 P5" in text.splitlines()


def test_custom_line_emitted_at_position():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.custom("M101")
    ops.job_end()
    lines = _text(_encode(ops)).splitlines()
    assert lines.index("M101") > lines.index("G1 X10 F1000 S100")


def test_custom_line_unresolved_vars_left_verbatim():
    ops = Ops()
    ops.job_start()
    ops.custom("; {unknown.var}")
    ops.job_end()
    text = _text(_encode(ops))
    assert "; {unknown.var}" in text.splitlines()


def test_custom_line_path_vars_expanded():
    ops = Ops()
    ops.job_start()
    ops.custom("; machine {machine.name}, first {job.extents[0]}mm")
    ops.job_end()
    ctx = _ctx(path_vars={"machine.name": "my-laser", "job.extents[0]": "10"})
    text = _text(_encode(ops, ctx=ctx))
    assert "; machine my-laser, first 10mm" in text.splitlines()


def test_custom_line_mid_layer_vars_expanded():
    ops = Ops()
    ops.job_start()
    ops.layer_start("layer-1")
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.custom("; cutting layer {layer.name}")
    ops.layer_end("layer-1")
    ops.job_end()
    ctx = _ctx(layer_path_vars={"layer-1": {"layer.name": "outline"}})
    text = _text(_encode(ops, ctx=ctx))
    assert "; cutting layer outline" in text.splitlines()


def test_custom_line_op_map_covers_emitted_line():
    ops = Ops()
    ops.job_start()
    ops.custom("M101")
    ops.job_end()
    result = _encode(ops)
    raw = _spans(result)
    spans = [struct.unpack_from("<II", raw, i) for i in range(0, len(raw), 8)]
    lines = _text(result).splitlines()

    start, length = spans[1]
    assert length == 1
    assert lines[start] == "M101"

    line_map = struct.unpack_from(f"<{len(lines)}i", _line_ops(result))
    assert line_map[start] == 1


# ── Air assist ──────────────────────────────────────────────────


def test_air_assist_on_off():
    ops = Ops()
    ops.job_start()
    ops.set_air_assist(AirAssistMode.ON)
    ops.set_power(1.0)
    ops.set_feed_rate(500)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(5.0, 5.0, 0.0)
    ops.set_air_assist(AirAssistMode.OFF)
    ops.job_end()
    text = _text(_encode(ops))
    assert "M8" in text
    assert "M9" in text


def test_air_assist_noop_when_same():
    ops = Ops()
    ops.job_start()
    ops.set_air_assist(AirAssistMode.ON)
    ops.set_air_assist(AirAssistMode.ON)
    ops.job_end()
    text = _text(_encode(ops))
    assert text.count("M8") == 1


def test_air_assist_off_at_job_end():
    ops = Ops()
    ops.job_start()
    ops.set_air_assist(AirAssistMode.ON)
    ops.job_end()
    text = _text(_encode(ops))
    lines = text.splitlines()
    assert lines[-2] == "M9"


# ── Coolant ─────────────────────────────────────────────────────


def test_coolant_flood():
    ops = Ops()
    ops.job_start()
    ops.set_coolant(CoolantMode.FLOOD)
    ops.job_end()
    assert "M8" in _text(_encode(ops))


def test_coolant_mist():
    ops = Ops()
    ops.job_start()
    ops.set_coolant(CoolantMode.MIST)
    ops.job_end()
    assert "M7" in _text(_encode(ops))


def test_coolant_off():
    ops = Ops()
    ops.job_start()
    ops.set_coolant(CoolantMode.FLOOD)
    ops.set_coolant(CoolantMode.OFF)
    ops.job_end()
    assert "M9" in _text(_encode(ops))


def test_coolant_noop_when_same():
    ops = Ops()
    ops.job_start()
    ops.set_coolant(CoolantMode.FLOOD)
    ops.set_coolant(CoolantMode.FLOOD)
    ops.job_end()
    assert _text(_encode(ops)).count("M8") == 1


def test_coolant_off_at_job_end():
    ops = Ops()
    ops.job_start()
    ops.set_coolant(CoolantMode.FLOOD)
    ops.job_end()
    text = _text(_encode(ops))
    lines = text.splitlines()
    assert lines[-1] == "M30"
    assert "M9" in lines


# ── Spindle ─────────────────────────────────────────────────────


def test_spindle_on():
    ops = Ops()
    ops.job_start()
    ops.set_spindle_rpm(12000)
    ops.job_end()
    assert "M3 S12000" in _text(_encode(ops))


def test_spindle_off():
    ops = Ops()
    ops.job_start()
    ops.set_spindle_rpm(12000)
    ops.set_spindle_rpm(0)
    ops.job_end()
    assert "M5" in _text(_encode(ops))


def test_spindle_change():
    ops = Ops()
    ops.job_start()
    ops.set_spindle_rpm(8000)
    ops.set_spindle_rpm(12000)
    ops.job_end()
    lines = _text(_encode(ops)).splitlines()
    m5_idx = next(i for i, line in enumerate(lines) if line == "M5")
    m3_idx = next(i for i, line in enumerate(lines) if line == "M3 S12000")
    assert m5_idx < m3_idx


def test_spindle_off_at_job_end():
    ops = Ops()
    ops.job_start()
    ops.set_spindle_rpm(12000)
    ops.job_end()
    text = _text(_encode(ops))
    lines = text.splitlines()
    assert lines[-1] == "M30"
    assert "M5" in lines


# ── Tool change ─────────────────────────────────────────────────


def test_tool_change():
    ops = Ops()
    ops.job_start()
    ops.set_head("h1")
    ops.job_end()
    ctx = _ctx(heads=[{"uid": "h1", "tool_number": 2, "max_power": 50.0}])
    assert "T2" in _text(_encode(ops, ctx=ctx))


def test_tool_change_noop_when_same():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.set_head("h0")
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.set_head("h0")
    ops.line_to(20.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops))
    assert text.count("T0") == 1


# ── Preamble / postscript ───────────────────────────────────────


def test_preamble_emitted():
    ops = Ops()
    ops.job_start()
    ops.job_end()
    lines = _text(_encode(ops)).splitlines()
    assert lines[0] == "G90"


def test_postscript_emitted():
    ops = Ops()
    ops.job_start()
    ops.job_end()
    lines = _text(_encode(ops)).splitlines()
    assert lines[-1] == "M30"


def test_wcs_injected_after_preamble():
    ops = Ops()
    ops.job_start()
    ops.job_end()
    ctx = _ctx(active_wcs="G55")
    d = GcodeDialectSpec(inject_wcs_after_preamble=True)
    lines = _text(_encode(ops, d, ctx)).splitlines()
    assert lines[0] == "G90"
    assert lines[1] == "G55"


# ── Op-map ──────────────────────────────────────────────────────


def test_op_map_job_start():
    ops = Ops()
    ops.job_start()
    ops.job_end()
    result = _encode(ops)
    spans = np.frombuffer(_spans(result), dtype=np.int32).reshape(-1, 2)
    assert spans[0][1] >= 1


def test_op_map_move():
    ops = Ops()
    ops.job_start()
    ops.move_to(10.0, 0.0, 0.0)
    ops.job_end()
    result = _encode(ops)
    spans = np.frombuffer(_spans(result), dtype=np.int32).reshape(-1, 2)
    assert spans[1][1] >= 1


def test_machine_code_to_op():
    ops = Ops()
    ops.job_start()
    ops.move_to(10.0, 0.0, 0.0)
    ops.job_end()
    result = _encode(ops)
    assert len(_line_ops(result)) > 0


# ── Macros ──────────────────────────────────────────────────────


def test_layer_start_macro():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.layer_start("L1")
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.layer_end("L1")
    ops.job_end()
    macros = {
        "layer_start": {
            "name": "ls",
            "code": ["; layer start"],
            "enabled": True,
        },
        "all_macros": {
            "ls": {
                "name": "ls",
                "code": ["; layer start"],
                "enabled": True,
            },
        },
    }
    text = _text(_encode(ops, ctx=_ctx(macros=macros)))
    assert "; layer start" in text


def test_disabled_macro_not_emitted():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.layer_start("L1")
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.layer_end("L1")
    ops.job_end()
    macros = {
        "layer_start": {
            "name": "ls",
            "code": ["; should not appear"],
            "enabled": False,
        },
        "all_macros": {},
    }
    text = _text(_encode(ops, ctx=_ctx(macros=macros)))
    assert "should not appear" not in text


def test_macro_include_expansion():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.layer_start("L1")
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.layer_end("L1")
    ops.job_end()
    macros = {
        "layer_start": {
            "name": "outer",
            "code": ["@include(inner)"],
            "enabled": True,
        },
        "all_macros": {
            "outer": {
                "name": "outer",
                "code": ["@include(inner)"],
                "enabled": True,
            },
            "inner": {
                "name": "inner",
                "code": ["; expanded"],
                "enabled": True,
            },
        },
    }
    text = _text(_encode(ops, ctx=_ctx(macros=macros)))
    assert "; expanded" in text


def test_macro_cycle_detection():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.layer_start("L1")
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.layer_end("L1")
    ops.job_end()
    macros = {
        "layer_start": {
            "name": "a",
            "code": ["@include(b)"],
            "enabled": True,
        },
        "all_macros": {
            "a": {"name": "a", "code": ["@include(b)"], "enabled": True},
            "b": {"name": "b", "code": ["@include(a)"], "enabled": True},
        },
    }
    result = _encode(ops, ctx=_ctx(macros=macros))
    assert result.variant == "MachineCode"


def test_macro_path_vars():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.layer_start("L1")
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.layer_end("L1")
    ops.job_end()
    macros = {
        "layer_start": {
            "name": "preamble",
            "code": ["; machine={machine.name}"],
            "enabled": True,
        },
        "all_macros": {
            "preamble": {
                "name": "preamble",
                "code": ["; machine={machine.name}"],
                "enabled": True,
            },
        },
    }
    ctx = _ctx(
        path_vars={"machine.name": "MyLaser"},
        macros=macros,
    )
    text = _text(_encode(ops, ctx=ctx))
    assert "; machine=MyLaser" in text


def _two_span_ops() -> Ops:
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.layer_start("L1")
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.layer_end("L1")
    ops.layer_start("L2")
    ops.move_to(0.0, 10.0, 0.0)
    ops.line_to(10.0, 10.0, 0.0)
    ops.layer_end("L2")
    ops.job_end()
    return ops


def test_layer_start_macro_by_uid():
    macros = {
        "layer_start": {
            "name": "default",
            "code": ["; default start"],
            "enabled": True,
        },
        "layer_start_by_uid": {
            "L1": {
                "name": "one",
                "code": ["; L1 start"],
                "enabled": True,
            },
            "L2": None,
        },
        "all_macros": {},
    }
    text = _text(_encode(_two_span_ops(), ctx=_ctx(macros=macros)))
    assert text.count("; L1 start") == 1
    assert "; default start" not in text


def test_layer_start_macro_by_uid_falls_back():
    macros = {
        "layer_start": {
            "name": "default",
            "code": ["; default start"],
            "enabled": True,
        },
        "layer_start_by_uid": {
            "OTHER": {
                "name": "other",
                "code": ["; other start"],
                "enabled": True,
            },
        },
        "all_macros": {},
    }
    text = _text(_encode(_two_span_ops(), ctx=_ctx(macros=macros)))
    assert text.count("; default start") == 2
    assert "; other start" not in text


def test_layer_start_macro_by_uid_disabled_suppresses_default():
    macros = {
        "layer_start": {
            "name": "default",
            "code": ["; default start"],
            "enabled": True,
        },
        "layer_start_by_uid": {
            "L1": {
                "name": "off",
                "code": ["; should not appear"],
                "enabled": False,
            },
            "L2": None,
        },
        "all_macros": {},
    }
    text = _text(_encode(_two_span_ops(), ctx=_ctx(macros=macros)))
    assert "; should not appear" not in text
    assert "; default start" not in text


def test_layer_end_macro_by_uid():
    macros = {
        "layer_end": {
            "name": "default",
            "code": ["; default end"],
            "enabled": True,
        },
        "layer_end_by_uid": {
            "L1": {
                "name": "one",
                "code": ["; L1 end"],
                "enabled": True,
            },
            "L2": None,
        },
        "all_macros": {},
    }
    text = _text(_encode(_two_span_ops(), ctx=_ctx(macros=macros)))
    assert text.count("; L1 end") == 1
    assert "; default end" not in text


# ── Preamble path vars ──────────────────────────────────────────


def test_preamble_path_vars():
    ops = Ops()
    ops.job_start()
    ops.job_end()
    ctx = _ctx(path_vars={"machine.name": "TestM"})
    d = GcodeDialectSpec(preamble=["; {machine.name}"])
    text = _text(_encode(ops, d, ctx))
    assert "; TestM" in text


# ── Extra axes ──────────────────────────────────────────────────


def test_extra_axes():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 10.0, 0.0, extra={Axis.A: 45.0})
    ops.job_end()
    text = _text(_encode(ops))
    assert "A45" in text


def test_extra_axes_omit_unchanged():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0, extra={Axis.A: 45.0})
    ops.line_to(20.0, 0.0, 0.0, extra={Axis.A: 45.0})
    ops.job_end()
    text = _text(_encode(ops))
    g1_lines = [
        line for line in text.splitlines() if line.startswith("G1 X20")
    ]
    assert all("A" not in line for line in g1_lines)


# ── Continuous laser mode ───────────────────────────────────────


def test_continuous_laser_no_m5_before_rapid():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.move_to(20.0, 0.0, 0.0)
    ops.line_to(30.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops, GcodeDialectSpec(continuous_laser_mode=True)))
    assert "M5" not in text


def test_continuous_laser_s0_on_rapid():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.move_to(20.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops, GcodeDialectSpec(continuous_laser_mode=True)))
    rapid_lines = [line for line in text.splitlines() if line.startswith("G0")]
    assert any("S0" in line for line in rapid_lines)


# ── WCS injection ───────────────────────────────────────────────


def test_layer_wcs_change():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.layer_start("L1")
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.layer_end("L1")
    ops.job_end()
    ctx = _ctx(
        active_wcs="G54",
        layer_wcs={"L1": "G55"},
    )
    d = GcodeDialectSpec(inject_wcs_after_preamble=True)
    text = _text(_encode(ops, d, ctx))
    assert "G55" in text


def test_layer_wcs_no_change_no_emit():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.layer_start("L1")
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.layer_end("L1")
    ops.job_end()
    ctx = _ctx(
        active_wcs="G54",
        layer_wcs={"L1": "G54"},
    )
    d = GcodeDialectSpec(inject_wcs_after_preamble=True)
    text = _text(_encode(ops, d, ctx))
    lines = text.splitlines()
    wcs_lines = [line for line in lines if line in ("G54", "G55")]
    assert len(wcs_lines) == 1


# ── Empty ops ───────────────────────────────────────────────────


def test_empty_job():
    ops = Ops()
    ops.job_start()
    ops.job_end()
    result = _encode(ops)
    assert result.variant == "MachineCode"
    assert "G90" in _text(result)
    assert "M30" in _text(result)


# ── Frequency / pulse width (state-only, no gcode) ─────────────


def test_frequency_no_gcode():
    ops = Ops()
    ops.job_start()
    ops.set_frequency(1000)
    ops.job_end()
    text = _text(_encode(ops))
    lines = [line for line in text.splitlines() if "F1000" in line]
    assert len(lines) == 0


def test_pulse_width_no_gcode():
    ops = Ops()
    ops.job_start()
    ops.set_pulse_width(50)
    ops.job_end()
    text = _text(_encode(ops))
    lines = [line for line in text.splitlines() if "50" in line]
    assert len(lines) == 0


# ── Power mode (constant vs dynamic) ────────────────────────────


def _cut_ops() -> Ops:
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    return ops


def test_dynamic_power_default_emits_m4():
    dialect = GcodeDialectSpec(focus_laser_on="M3 S{power:.0f}")
    text = _text(_encode(_cut_ops(), dialect))
    assert "M4 S100" in text
    assert "M3 S100" not in text


def test_explicit_dynamic_power_emits_m4():
    ops = Ops()
    ops.job_start()
    ops.set_power_mode(PowerMode.DYNAMIC)
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    dialect = GcodeDialectSpec(focus_laser_on="M3 S{power:.0f}")
    text = _text(_encode(ops, dialect))
    assert "M4 S100" in text


def test_constant_power_emits_m3():
    ops = Ops()
    ops.job_start()
    ops.set_power_mode(PowerMode.CONSTANT)
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    dialect = GcodeDialectSpec(focus_laser_on="M3 S{power:.0f}")
    text = _text(_encode(ops, dialect))
    assert "M3 S100" in text
    assert "M4 S100" not in text


def test_constant_power_scales_by_head_max():
    ops = Ops()
    ops.job_start()
    ops.set_power_mode(PowerMode.CONSTANT)
    ops.set_power(0.5)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    dialect = GcodeDialectSpec(focus_laser_on="M3 S{power:.0f}")
    ctx = _ctx(heads=[{"uid": "h0", "tool_number": 0, "max_power": 200.0}])
    text = _text(_encode(ops, dialect, ctx))
    assert "M3 S100" in text


def test_constant_power_empty_focus_template_falls_back():
    ops = _cut_ops()
    ops.set_power_mode(PowerMode.CONSTANT)
    dialect = GcodeDialectSpec(focus_laser_on="")
    text = _text(_encode(ops, dialect))
    assert "M4 S100" in text
    assert "M3 S100" not in text


def test_mode_switch_back_to_dynamic_reemits():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.set_power_mode(PowerMode.CONSTANT)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(5.0, 0.0, 0.0)
    ops.set_power_mode(PowerMode.DYNAMIC)
    ops.move_to(10.0, 0.0, 0.0)
    ops.line_to(15.0, 0.0, 0.0)
    ops.job_end()
    dialect = GcodeDialectSpec(focus_laser_on="M3 S{power:.0f}")
    text = _text(_encode(ops, dialect))
    lines = text.splitlines()
    m3_idx = next(i for i, line in enumerate(lines) if line == "M3 S100")
    m4_idxs = [i for i, line in enumerate(lines) if line == "M4 S100"]
    m5_idx = lines.index("M5")
    assert len(m4_idxs) == 2
    assert m3_idx < m4_idxs[0] < m5_idx < m4_idxs[1]


def test_mode_switch_while_active_reemits():
    ops = Ops()
    ops.job_start()
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.set_power_mode(PowerMode.DYNAMIC)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(5.0, 0.0, 0.0)
    ops.set_power_mode(PowerMode.CONSTANT)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    dialect = GcodeDialectSpec(focus_laser_on="M3 S{power:.0f}")
    text = _text(_encode(ops, dialect))
    lines = text.splitlines()
    m4_idx = next(i for i, line in enumerate(lines) if line == "M4 S100")
    m3_idx = next(i for i, line in enumerate(lines) if line == "M3 S100")
    m5_idx = lines.index("M5")
    assert m4_idx < m3_idx < m5_idx
    assert text.count("M3 S100") == 1


def test_mode_switch_before_cut_defers_to_laser_on():
    ops = Ops()
    ops.job_start()
    ops.set_power_mode(PowerMode.CONSTANT)
    ops.set_power(1.0)
    ops.set_feed_rate(1000)
    ops.set_power_mode(PowerMode.DYNAMIC)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    dialect = GcodeDialectSpec(focus_laser_on="M3 S{power:.0f}")
    text = _text(_encode(ops, dialect))
    assert text.count("M4 S100") == 1
    assert "M3 S100" not in text


def test_constant_mode_mach4_dialect_uses_same_template():
    ops = _cut_ops()
    ops.set_power_mode(PowerMode.CONSTANT)
    dialect = GcodeDialectSpec(
        laser_on="M67 E0 Q{power:.0f}",
        focus_laser_on="M67 E0 Q{power:.0f}",
    )
    text = _text(_encode(ops, dialect))
    assert "M67 E0 Q100" in text


# ── Power cap ────────────────────────────────────────────────────


def test_power_cap_clamps_set_power():
    ops = Ops()
    ops.job_start()
    ops.set_power(0.8)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops, ctx=_ctx(power_cap=0.1)))
    assert "M4 S10" in text
    assert "M4 S80" not in text


def test_power_cap_keeps_lower_power():
    ops = Ops()
    ops.job_start()
    ops.set_power(0.05)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops, ctx=_ctx(power_cap=0.1)))
    assert "M4 S5" in text


def test_power_cap_zero_disables_beam():
    ops = Ops()
    ops.job_start()
    ops.set_power(0.8)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops, ctx=_ctx(power_cap=0.0)))
    assert "M4" not in text


def test_power_cap_clamps_scanline_power():
    ops = Ops()
    ops.job_start()
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.scan_to(10.0, 0.0, 0.0, power_values=[255, 128, 0])
    ops.job_end()
    text = _text(_encode(ops, ctx=_ctx(power_cap=0.1)))
    assert "M4 S10" in text
    assert "M4 S100" not in text
    assert "M4 S50" not in text


def test_power_cap_absent_leaves_power_untouched():
    ops = Ops()
    ops.job_start()
    ops.set_power(0.8)
    ops.set_feed_rate(1000)
    ops.move_to(0.0, 0.0, 0.0)
    ops.line_to(10.0, 0.0, 0.0)
    ops.job_end()
    text = _text(_encode(ops, ctx=_ctx(power_cap=None)))
    assert "M4 S80" in text


# ── Spindle direction / rigid tapping ───────────────────────────


def test_spindle_direction_ccw_emits_m4():
    """The previously unreachable spindle_on_ccw dialect template is
    selected by a SET_SPINDLE_DIRECTION command."""
    ops = Ops()
    ops.job_start()
    # Direction set before the spindle turns on: it starts in CCW.
    ops.set_spindle_direction(SpindleDirection.CCW)
    ops.set_spindle_rpm(1000)
    ops.job_end()
    text = _text(_encode(ops))
    assert "M4 S1000" in text
    # Never turns on clockwise (watch out for the M30 postscript).
    assert "M3 S" not in text


def test_spindle_reversal_stops_before_restarting():
    """A direction change while running emits M5 first, then the
    spindle-on line for the new direction at the same speed."""
    ops = Ops()
    ops.job_start()
    ops.set_spindle_rpm(1000)
    ops.set_spindle_direction(SpindleDirection.CCW)
    ops.set_spindle_direction(SpindleDirection.CW)
    ops.job_end()
    lines = _text(_encode(ops)).splitlines()
    assert lines.count("M5") >= 2
    first_ccw = next(i for i, line in enumerate(lines) if line == "M4 S1000")
    restart = next(
        i
        for i, line in enumerate(lines)
        if line == "M3 S1000" and i > first_ccw
    )
    assert lines[first_ccw - 1] == "M5"
    assert lines[restart - 1] == "M5"


def test_rigid_tap_cycle_gcode():
    """A rigid-tapping fragment: sync pitch turns the feed into
    pitch * rpm, the reversal sequence is M3 → M5/M4 → M5/M3."""
    ops = Ops()
    ops.job_start()
    ops.set_spindle_rpm(500)
    ops.set_sync_pitch(1.0)
    ops.line_to(0.0, 0.0, -3.0)
    ops.set_spindle_direction(SpindleDirection.CCW)
    ops.line_to(0.0, 0.0, 0.0)
    ops.set_spindle_direction(SpindleDirection.CW)
    ops.set_sync_pitch(0.0)
    ops.job_end()
    text = _text(_encode(ops))
    lines = text.splitlines()
    # Synchronized feed = 1.0 mm/rev * 500 rpm = 500 mm/min.
    assert "G1 F500" in text
    assert text.count("G1 Z-3 F500") == 1
    assert text.count("G1 Z0 F500") == 1
    m3_idx = next(i for i, line in enumerate(lines) if line == "M3 S500")
    m4_idx = next(i for i, line in enumerate(lines) if line == "M4 S500")
    assert m3_idx < m4_idx
    assert lines[m4_idx - 1] == "M5"
    assert "M3 S500" in lines[m4_idx + 1 :]
