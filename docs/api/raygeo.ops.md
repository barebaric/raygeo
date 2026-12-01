---
title: raygeo.ops
sidebar_label: raygeo.ops
---

Command sequence (Ops) manipulation for CNC motion control.

Ops is a container of ordered commands (move, line, arc, bezier, state changes like power/feed) that
defines a complete machining job. It supports building sequences programmatically (move_to, line_to,
arc_to, etc.), transforming them (translate, rotate, scale, transform with 4x4 matrices), clipping
to rectangles or regions, linearizing curves, estimating processing time, and serializing to dict or
numpy arrays for persistence.

The module also provides command-type enumerations (CommandType, CommandCategory, SectionType),
machine State tracking (power, feed, coolant, air_assist, head_coolant, power_mode, frequency), and
an Axis bitflag for multi-axis machines.

## CommandInfo

Detailed information about a single command in an Ops sequence.

Returned by **Ops.inspect** and provides the full set of parameters for any command type in a
structured form.

### `air_assist`

```python
air_assist: Optional[state.AirAssistMode]
```

Air assist mode, if a SetAirAssist command.

### `center_offset`

```python
center_offset: Optional[tuple[float, float]]
```

Arc centre offset from start point, if an arc command.

### `clockwise`

```python
clockwise: Optional[bool]
```

Whether an arc is clockwise, if an arc command.

### `control`

```python
control: Optional[tuple[float, float, float]]
```

Quadratic-Bezier control point, if a quad. Bezier command.

### `control1`

```python
control1: Optional[tuple[float, float, float]]
```

First cubic-Bezier control point, if a Bezier command.

### `control2`

```python
control2: Optional[tuple[float, float, float]]
```

Second cubic-Bezier control point, if a Bezier command.

### `coolant`

```python
coolant: Optional[state.CoolantMode]
```

Coolant mode, if a SetCoolant command.

### `custom_text`

```python
custom_text: Optional[str]
```

Raw machine-code text, if a Custom command.

### `duration_ms`

```python
duration_ms: Optional[float]
```

Dwell duration in ms, if a dwell command.

### `end`

```python
end: Optional[tuple[float, float, float]]
```

Endpoint of the command in 3D space, if applicable.

### `extra_axes`

```python
extra_axes: Optional[dict]
```

Extra axis positions, if any.

### `feed_rate`

```python
feed_rate: Optional[int]
```

Feed rate setting, if a SetFeedRate command.

### `frequency`

```python
frequency: Optional[int]
```

Laser frequency (Hz), if a frequency-setting command.

### `head_coolant`

```python
head_coolant: Optional[state.HeadCoolantMode]
```

Head coolant mode, if a SetHeadCoolant command.

### `head_uid`

```python
head_uid: Optional[str]
```

Unique identifier of the active head, if a head-setting command.

### `layer_uid`

```python
layer_uid: Optional[str]
```

Unique identifier of the active layer, if a layer-start command.

### `power`

```python
power: Optional[float]
```

Power level (0–1), if a power-setting command.

### `power_mode`

```python
power_mode: Optional[state.PowerMode]
```

Power mode, if a SetPowerMode command.

### `power_values`

```python
power_values: Optional[bytes]
```

Per-step power byte values for scan-to commands.

### `pulse_width`

```python
pulse_width: Optional[float]
```

Laser pulse width (µs), if a pulse-width-setting command.

### `rapid_rate`

```python
rapid_rate: Optional[int]
```

Rapid rate setting, if a SetRapidRate command.

### `section_type`

```python
section_type: Optional[types.SectionType]
```

Section type, if a section marker.

### `spindle_direction`

```python
spindle_direction: Optional[state.SpindleDirection]
```

Spindle direction, if a SetSpindleDirection command.

### `spindle_rpm`

```python
spindle_rpm: Optional[int]
```

Spindle RPM, if a SetSpindleRpm command.

### `state`

```python
state: Optional[state.State]
```

State snapshot at this command, if present.

### `sync_pitch`

```python
sync_pitch: Optional[float]
```

Sync pitch (mm/rev), if a SetSyncPitch command.

### `type_`

```python
type_: types.CommandType
```

The type of this command (e.g. Move, Line, Arc, Bezier, ScanTo, …).

### `workpiece_uid`

```python
workpiece_uid: Optional[str]
```

Unique identifier of the active workpiece, if a workpiece-start command.

## CompiledScene3D

Top-level output of **Ops.compile_scene_3d**.

### `groups`

```python
groups: list[VertexGroup]
```

### `laser_uid_order`

```python
laser_uid_order: list[str]
```

### `layer_infos`

```python
layer_infos: list[LayerInfo]
```

## LayerInfo

One layer's metadata from compilation.

### `activation_cmd_idx`

```python
activation_cmd_idx: int
```

### `axis_position`

```python
axis_position: float
```

### `cmd_end`

```python
cmd_end: int
```

### `cmd_start`

```python
cmd_start: int
```

### `diameter`

```python
diameter: float
```

### `has_scanlines`

```python
has_scanlines: bool
```

### `is_rotary`

```python
is_rotary: bool
```

### `reverse`

```python
reverse: bool
```

### `scanline_laser`

```python
scanline_laser: str
```

## Ops

A sequence of machining operations (commands).

`Ops` is a container of ordered commands that define a complete machining job. It supports building
command sequences programmatically, transforming them, clipping, serializing, and more.

Use the builder methods (`move_to`, `line_to`, `arc_to`, etc.) to construct a sequence, or load from
geometry/dict/numpy arrays.

### `last_move_to`

```python
last_move_to: tuple[float, float, float]
```

The last `(x, y, z)` endpoint from a MoveTo command.

### `scanline_count`

```python
scanline_count: int
```

Return the number of scanline commands in the sequence.

### `air_assist()`

```python
air_assist(idx: int) -> state.AirAssistMode
```

Get the air assist mode from a SetAirAssist command.

**Raises:** `TypeError` — If the command is not a SetAirAssist.

| Parameter    | Type                  | Description           |
| ------------ | --------------------- | --------------------- |
| `idx`        | `int`                 | Command index.        |
| _Returns_    | `state.AirAssistMode` | The air assist mode.  |
| _Complexity_ |                       | O(1) time, O(1) space |

### `apply_bidir_scan_offset()`

```python
apply_bidir_scan_offset(offset_mm: float) -> None
```

Correct X misalignment between left-to-right and right-to-left raster passes.

For every raster pass (a `MoveTo` followed by a `ScanLine`), if the pass runs right-to-left, both
the entry `MoveTo` and the `ScanLine` endpoint are shifted along X by `offset_mm`. Left-to-right
passes are left untouched.

| Parameter    | Type    | Description                                   |
| ------------ | ------- | --------------------------------------------- |
| `offset_mm`  | `float` | Offset in millimeters to apply to RTL passes. |
| _Returns_    | `None`  |                                               |
| _Complexity_ |         | O(n) time, O(n) space                         |

![Bidirectional scan offset correction](images/ops-transform-bidir-scan-offset-bidir-scan-offset.png)

*Bidirectional scan offset correction*

### `apply_drag_knife()`

```python
apply_drag_knife(offset_mm: float, swivel_angle_deg: float) -> None
```

Apply drag-knife compensation to vector contour paths.

Rewrites each contour into the pivot path a trailing-blade drag knife must follow: half-circle
arc-in at the start, trailing offset along the cut path, swivel arcs at corners (within the swivel
tolerance) and lift-pivot-plunge at sharper corners, plus a half-circle arc-out at the end.

| Parameter          | Type    | Description                                                      |
| ------------------ | ------- | ---------------------------------------------------------------- |
| `offset_mm`        | `float` | Distance between blade tip and pivot.                            |
| `swivel_angle_deg` | `float` | Maximum direction change (degrees) swiveled with the blade down. |
| _Returns_          | `None`  |                                                                  |
| _Complexity_       |         | O(n) time, O(n) space                                            |

![Drag-knife pivot path around a square contour](images/ops-transform-drag-knife-drag-knife.png)

*Drag-knife pivot path around a square contour*

### `apply_lead_in_out()`

```python
apply_lead_in_out(lead_in_mm: float, lead_out_mm: float) -> None
```

Apply lead-in and lead-out to vector contour paths.

For each contour within a VECTOR_OUTLINE section, extends the toolpath with zero-power lead-in and
lead-out segments along the tangent direction at the path start and end.

| Parameter     | Type    | Description                       |
| ------------- | ------- | --------------------------------- |
| `lead_in_mm`  | `float` | Lead-in distance in millimeters.  |
| `lead_out_mm` | `float` | Lead-out distance in millimeters. |
| _Returns_     | `None`  |                                   |
| _Complexity_  |         | O(n) time, O(n) space             |

![Lead-in and lead-out paths](images/ops-transform-lead-in-out-lead-in-out.png)

*Lead-in and lead-out paths*

### `apply_merge_scanlines()`

```python
apply_merge_scanlines(
    acceleration: float,
    cut_speed: float,
    rapid_speed: float,
    max_gap_mm: float = 0.0,
    tolerance: float = 0.05,
) -> None
```

Merge collinear cut lines into acceleration-aware scanlines.

Bridges the gaps between parallel cut lines on the same scan row at zero power when the machine's
acceleration profile makes the merged sweep faster than decelerating, traveling, and
re-accelerating.

| Parameter      | Type           | Description                                                                  |
| -------------- | -------------- | ---------------------------------------------------------------------------- |
| `acceleration` | `float`        | Machine acceleration in mm/s².                                               |
| `cut_speed`    | `float`        | Fallback cut speed in mm/min.                                                |
| `rapid_speed`  | `float`        | Fallback rapid speed in mm/min.                                              |
| `max_gap_mm`   | `float = 0.0`  | Manual ceiling on bridged gaps in mm (0 = unlimited).                        |
| `tolerance`    | `float = 0.05` | Maximum perpendicular distance for two parallel lines to share a row, in mm. |
| _Returns_      | `None`         |                                                                              |
| _Complexity_   |                | O(n log n) time, O(n) space                                                  |

![Scanline merging across gaps: engaged at low acceleration, declined when it would lose time](images/ops-transform-merge-scanlines-apply-merge-scanlines.png)

*Scanline merging across gaps: engaged at low acceleration, declined when it would lose time*

### `apply_multipass()`

```python
apply_multipass(passes: int, z_step_down: float) -> None
```

Repeats the ops sequence multiple times, optionally stepping down the Z axis after each pass.

| Parameter     | Type    | Description                              |
| ------------- | ------- | ---------------------------------------- |
| `passes`      | `int`   | Total number of passes (must be >= 1).   |
| `z_step_down` | `float` | Z distance to move down after each pass. |
| _Returns_     | `None`  |                                          |
| _Complexity_  |         | O(n * passes) time, O(n * passes) space  |

![Multi-pass with Z stepping](images/ops-transform-multipass-multipass.png)

*Multi-pass with Z stepping*

### `apply_overscan()`

```python
apply_overscan(distance_mm: float) -> None
```

Apply overscan to raster lines.

Extends raster line start/end points by `distance_mm` along the line direction, adding zero-power
lead-in and lead-out segments for constant engraving velocity.

| Parameter     | Type    | Description                       |
| ------------- | ------- | --------------------------------- |
| `distance_mm` | `float` | Overscan distance in millimeters. |
| _Returns_     | `None`  |                                   |
| _Complexity_  |         | O(n) time, O(n) space             |

![Overscan applied to raster lines](images/ops-transform-overscan-overscan.png)

*Overscan applied to raster lines*

### `apply_state()`

```python
apply_state(state: state.State) -> None
```

Emit the state commands needed to reach *state*.

Power is always emitted (default 0.0). All other fields are emitted only when set (non-None).
Domain-neutral: does not decide what values to use, just emits them.

| Parameter    | Type          | Description                                          |
| ------------ | ------------- | ---------------------------------------------------- |
| `state`      | `state.State` | The target state to apply.                           |
| _Returns_    | `None`        |                                                      |
| _Complexity_ |               | O(k) time where k = number of set fields, O(k) space |

### `apply_tab_gaps()`

```python
apply_tab_gaps(clips: Sequence[tuple[float, float, float]]) -> None
```

Apply holding tabs as gaps in the toolpath.

For each clip point, the closest subpath is found and a gap of the specified width is cut at the
nearest point on the path. Only `VECTOR_OUTLINE` sections are modified.

| Parameter    | Type                                   | Description                                                  |
| ------------ | -------------------------------------- | ------------------------------------------------------------ |
| `clips`      | `Sequence[tuple[float, float, float]]` | List of `(x, y, width)` tuples defining tab positions.       |
| _Returns_    | `None`                                 |                                                              |
| _Complexity_ |                                        | O(n * k) time, O(1) space where k is the number of tab clips |

![Tab operations on a rectangle](images/ops-transform-tabs-tab-operations.png)

*Tab operations on a rectangle*

### `apply_tab_power()`

```python
apply_tab_power(
    clips: Sequence[tuple[float, float, float]],
    tab_power: float,
    original_power: float,
) -> None
```

Apply holding tabs by reducing power in tab regions.

Instead of cutting a gap, the power is lowered in the tab area so the material stays connected but
weaker. Only `VECTOR_OUTLINE` sections are modified.

| Parameter        | Type                                   | Description                                                  |
| ---------------- | -------------------------------------- | ------------------------------------------------------------ |
| `clips`          | `Sequence[tuple[float, float, float]]` | List of `(x, y, width)` tuples defining tab positions.       |
| `tab_power`      | `float`                                | Power level inside tab regions (0.0–1.0).                    |
| `original_power` | `float`                                | Normal cutting power to restore after the tab.               |
| _Returns_        | `None`                                 |                                                              |
| _Complexity_     |                                        | O(n * k) time, O(1) space where k is the number of tab clips |

### `apply_tangential_knife()`

```python
apply_tangential_knife(
    angle_tolerance_deg: float,
    radius_tolerance_mm: float,
    safe_z: float,
) -> None
```

Add tangential-knife A-axis rotation to vector contour paths.

Attaches the path heading in degrees as an `A` extra axis to every moving command of each contour.
Heading changes beyond `angle_tolerance_deg` (or arcs tighter than `radius_tolerance_mm`) lift the
knife to `safe_z`, rotate in the air, and plunge back in; smaller changes rotate the blade in place
with the knife down.

| Parameter             | Type    | Description                                                   |
| --------------------- | ------- | ------------------------------------------------------------- |
| `angle_tolerance_deg` | `float` | Maximum heading change (degrees) rotated with the knife down. |
| `radius_tolerance_mm` | `float` | Arcs tighter than this radius force a lift.                   |
| `safe_z`              | `float` | Z height used for lifting the knife.                          |
| _Returns_             | `None`  |                                                               |
| _Complexity_          |         | O(n) time, O(n) space                                         |

![Tangential knife path with A-axis rotation lifts](images/ops-transform-tangential-knife-tangential-knife.png)

*Tangential knife path with A-axis rotation lifts*

### `apply_transformers()`

```python
apply_transformers(
    transformers: Sequence[Any],
    progress_cb: Optional[Any] = None,
) -> None
```

Apply a batch of transformers in a single call.

The *transformers* list may contain any of the typed spec objects defined in
**raygeo.ops.transform** (`SmoothSpec`, `OptimizeSpec`, `MergeLinesSpec`, `OverscanSpec`,
`LeadInOutSpec`, `MultiPassSpec`, `CropSpec`, `TabsSpec`, `BidirScanOffsetSpec`). The transformers
are sorted by execution phase (geometry refinement -> path interruption -> post-processing) and
applied in order.

**Raises:** `TypeError` — If any element is not a known spec type.

**Raises:** `RuntimeError` — If the loop was cancelled.

| Parameter      | Type                   | Description                                                                                                                                                                                           |
| -------------- | ---------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `transformers` | `Sequence[Any]`        | List of typed spec objects.                                                                                                                                                                           |
| `progress_cb`  | `Optional[Any] = None` | Optional callable `(progress, message)` that also exposes an `is_cancelled()` method; called before each transformer. If `is_cancelled()` returns `True` the loop aborts before the next transformer. |
| _Returns_      | `None`                 |                                                                                                                                                                                                       |

### `arc_params()`

```python
arc_params(idx: int) -> tuple[float, float, bool]
```

Get the arc parameters (center offset i, j, and clockwise flag).

**Raises:** `TypeError` — If the command is not an ArcTo.

| Parameter    | Type                        | Description                |
| ------------ | --------------------------- | -------------------------- |
| `idx`        | `int`                       | Command index.             |
| _Returns_    | `tuple[float, float, bool]` | `(i, j, clockwise)` tuple. |
| _Complexity_ |                             | O(1) time, O(1) space      |

### `arc_to()`

```python
arc_to(
    x: float,
    y: float,
    i: float,
    j: float,
    clockwise: bool = True,
    z: float = 0.0,
    extra: Optional[dict] = None,
) -> None
```

Add a circular arc to the given coordinates.

| Parameter    | Type                    | Description                                  |
| ------------ | ----------------------- | -------------------------------------------- |
| `x`          | `float`                 | End X coordinate.                            |
| `y`          | `float`                 | End Y coordinate.                            |
| `i`          | `float`                 | I offset from current point to arc center.   |
| `j`          | `float`                 | J offset from current point to arc center.   |
| `clockwise`  | `bool = True`           | Whether the arc is clockwise (default True). |
| `z`          | `float = 0.0`           | End Z coordinate (default 0.0).              |
| `extra`      | `Optional[dict] = None` | Optional dict of extra axis values.          |
| _Returns_    | `None`                  |                                              |
| _Complexity_ |                         | O(1) time, O(1) space                        |

### `bake_visual_positions()`

```python
bake_visual_positions() -> Ops
```

Bake visual positions into a new Ops.

For every moving command, replaces Y with the rotary degrees value from extra_axes. Non-moving
commands are copied as-is.

| Parameter | Type  | Description |
| --------- | ----- | ----------- |
| _Returns_ | `Ops` |             |

### `bezier_params()`

```python
bezier_params(
    idx: int,
) -> tuple[tuple[float, float, float], tuple[float, float, float]]
```

Get the cubic bezier control points.

**Raises:** `TypeError` — If the command is not a BezierTo.

| Parameter    | Type                                                            | Description                                          |
| ------------ | --------------------------------------------------------------- | ---------------------------------------------------- |
| `idx`        | `int`                                                           | Command index.                                       |
| _Returns_    | `tuple[tuple[float, float, float], tuple[float, float, float]]` | `((c1x, c1y, c1z), (c2x, c2y, c2z))` control points. |
| _Complexity_ |                                                                 | O(1) time, O(1) space                                |

### `bezier_to()`

```python
bezier_to(
    control1: tuple[float, float, float],
    control2: tuple[float, float, float],
    end: tuple[float, float, float],
    extra: Optional[dict] = None,
) -> None
```

Add a cubic bezier curve to the given endpoint.

| Parameter    | Type                         | Description                         |
| ------------ | ---------------------------- | ----------------------------------- |
| `control1`   | `tuple[float, float, float]` | First control point `(x, y, z)`.    |
| `control2`   | `tuple[float, float, float]` | Second control point `(x, y, z)`.   |
| `end`        | `tuple[float, float, float]` | End point `(x, y, z)`.              |
| `extra`      | `Optional[dict] = None`      | Optional dict of extra axis values. |
| _Returns_    | `None`                       |                                     |
| _Complexity_ |                              | O(1) time, O(1) space               |

### `build_cumulative_time_index()`

```python
build_cumulative_time_index(
    default_feed_rate: float = 1000.0,
    default_rapid_rate: float = 3000.0,
    acceleration: float = 1000.0,
) -> list[float]
```

Cumulative execution time (seconds) of every command in the sequence.

Returns a list with one entry per command, where entry *i* is the total simulated time elapsed once
command *i* has executed. State changes (except dwells) and markers contribute zero time. The result
is cached per parameter set and invalidated when the ops are mutated.

| Parameter            | Type             | Description                                           |
| -------------------- | ---------------- | ----------------------------------------------------- |
| `default_feed_rate`  | `float = 1000.0` | Default feed rate (default 1000.0).                   |
| `default_rapid_rate` | `float = 3000.0` | Default rapid rate (default 3000.0).                  |
| `acceleration`       | `float = 1000.0` | Acceleration value (default 1000.0).                  |
| _Returns_            | `list[float]`    | List of cumulative times in seconds, one per command. |
| _Complexity_         |                  | O(n) time, O(n) space                                 |

### `cap_power()`

```python
cap_power(max_power: float) -> None
```

Cap all laser power at a maximum, in place.

`SetPower` commands are clamped to `max_power` (a 0-1 fraction of maximum power) and per-dot 8-bit
scanline power values are clamped to the equivalent byte cap. All other commands are left unchanged.
The command buffer is only re-allocated (CoW) when it is still shared with another Ops clone.

| Parameter    | Type    | Description                                                                 |
| ------------ | ------- | --------------------------------------------------------------------------- |
| `max_power`  | `float` | Maximum power fraction (0-1). Values outside the range are clamped into it. |
| _Returns_    | `None`  |                                                                             |
| _Complexity_ |         | O(n) time, O(1) additional space                                            |

### `category()`

```python
category(idx: int) -> types.CommandCategory
```

Get the **CommandCategory** at the given index.

| Parameter    | Type                    | Description                              |
| ------------ | ----------------------- | ---------------------------------------- |
| `idx`        | `int`                   | Command index (negative = from end).     |
| _Returns_    | `types.CommandCategory` | The category (MOVING, STATE, or MARKER). |
| _Complexity_ |                         | O(1) time, O(1) space                    |

### `clear()`

```python
clear() -> None
```

Remove all commands from this Ops sequence.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(1) time, O(1) space |

### `clip_at()`

```python
clip_at(x: float, y: float, width: float) -> bool
```

Clip at a single vertical swath, keeping commands that intersect the band.

| Parameter    | Type    | Description                                       |
| ------------ | ------- | ------------------------------------------------- |
| `x`          | `float` | X coordinate of the left edge.                    |
| `y`          | `float` | Y coordinate (used to find the relevant segment). |
| `width`      | `float` | Width of the band.                                |
| _Returns_    | `bool`  | True if any commands were kept.                   |
| _Complexity_ |         | O(n) time, O(1) space                             |

### `clip_ops_to_regions()`

```python
clip_ops_to_regions(
    regions: Sequence[Sequence[tuple[float, float]]],
    tolerance: float = 0.3,
) -> None
```

Clip paths using polygonal regions as boundaries; keeps what is inside.

| Parameter    | Type                                      | Description                                                         |
| ------------ | ----------------------------------------- | ------------------------------------------------------------------- |
| `regions`    | `Sequence[Sequence[tuple[float, float]]]` | List of polygons, each being a list of `(x, y)` vertices.           |
| `tolerance`  | `float = 0.3`                             | Approximation tolerance (default 0.3).                              |
| _Returns_    | `None`                                    |                                                                     |
| _Complexity_ |                                           | O(n * m) time, O(n) space where m is the number of polygon vertices |

### `clip_rect()`

```python
clip_rect(rect: tuple[float, float, float, float]) -> Ops
```

Clip this sequence to a rectangle, keeping only commands inside.

| Parameter    | Type                                | Description                                         |
| ------------ | ----------------------------------- | --------------------------------------------------- |
| `rect`       | `tuple[float, float, float, float]` | `(x_min, y_min, x_max, y_max)`.                     |
| _Returns_    | `Ops`                               | A new Ops sequence containing the clipped commands. |
| _Complexity_ |                                     | O(n) time, O(n) space                               |

![Ops paths clipped to a rectangle](images/ops-transform-clip-clip-rect.png)

*Ops paths clipped to a rectangle*

### `clip_to_regions()`

```python
clip_to_regions(
    regions: Sequence[Sequence[tuple[float, float]]],
    tolerance: float = 0.3,
) -> None
```

Clip paths to the given polygonal regions, keeping only what is inside.

| Parameter    | Type                                      | Description                                                         |
| ------------ | ----------------------------------------- | ------------------------------------------------------------------- |
| `regions`    | `Sequence[Sequence[tuple[float, float]]]` | List of polygons, each being a list of `(x, y)` vertices.           |
| `tolerance`  | `float = 0.3`                             | Approximation tolerance (default 0.3).                              |
| _Returns_    | `None`                                    |                                                                     |
| _Complexity_ |                                           | O(n * m) time, O(n) space where m is the number of polygon vertices |

### `close_path()`

```python
close_path() -> None
```

Close the current sub-path by adding a line back to the start.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(1) time, O(1) space |

### `command_type()`

```python
command_type(idx: int) -> types.CommandType
```

Get the **CommandType** at the given index.

| Parameter    | Type                | Description                          |
| ------------ | ------------------- | ------------------------------------ |
| `idx`        | `int`               | Command index (negative = from end). |
| _Returns_    | `types.CommandType` | The **CommandType** of the command.  |
| _Complexity_ |                     | O(1) time, O(1) space                |

### `compile_scene_3d()`

```python
compile_scene_3d(world_to_visual: Any, layer_configs: dict) -> CompiledScene3D
```

Compile this Ops into GPU-ready 3D scene data.

| Parameter         | Type              | Description                                                                                                              |
| ----------------- | ----------------- | ------------------------------------------------------------------------------------------------------------------------ |
| `world_to_visual` | `Any`             | 4x4 transform matrix as a list of lists.                                                                                 |
| `layer_configs`   | `dict`            | Dict mapping layer UID to `{"rotary_enabled": bool, "rotary_diameter": float, "axis_position": float, "reverse": bool}`. |
| _Returns_         | `CompiledScene3D` | A **CompiledScene3D** containing vertex groups, layer infos, and laser UID order.                                        |

### `coolant()`

```python
coolant(idx: int) -> state.CoolantMode
```

Get the coolant mode from a SetCoolant command.

**Raises:** `TypeError` — If the command is not a SetCoolant.

| Parameter    | Type                | Description           |
| ------------ | ------------------- | --------------------- |
| `idx`        | `int`               | Command index.        |
| _Returns_    | `state.CoolantMode` | The coolant mode.     |
| _Complexity_ |                     | O(1) time, O(1) space |

### `copy()`

```python
copy() -> Ops
```

Return a deep copy of this Ops sequence.

| Parameter    | Type  | Description           |
| ------------ | ----- | --------------------- |
| _Returns_    | `Ops` | A new `Ops` instance. |
| _Complexity_ |       | O(n) time, O(n) space |

### `copy_command_from()`

```python
copy_command_from(source: Ops, idx: int) -> None
```

Copy a single command from another Ops sequence into this one.

| Parameter    | Type   | Description                   |
| ------------ | ------ | ----------------------------- |
| `source`     | `Ops`  | The source Ops sequence.      |
| `idx`        | `int`  | Index of the command to copy. |
| _Returns_    | `None` |                               |
| _Complexity_ |        | O(1) time, O(1) space         |

### `count_cutting()`

```python
count_cutting() -> int
```

Return the number of cutting commands in this sequence.

Counts all LineTo, ArcTo, BezierTo, QuadraticBezierTo, and ScanLine commands.

| Parameter    | Type  | Description                 |
| ------------ | ----- | --------------------------- |
| _Returns_    | `int` | Number of cutting commands. |
| _Complexity_ |       | O(n) time, O(1) space       |

### `count_scanline()`

```python
count_scanline() -> int
```

Return the number of ScanLine (raster power) commands in this sequence.

| Parameter    | Type  | Description                  |
| ------------ | ----- | ---------------------------- |
| _Returns_    | `int` | Number of scanline commands. |
| _Complexity_ |       | O(n) time, O(1) space        |

### `count_travel()`

```python
count_travel() -> int
```

Return the number of travel (MoveTo) commands in this sequence.

| Parameter    | Type  | Description                |
| ------------ | ----- | -------------------------- |
| _Returns_    | `int` | Number of travel commands. |
| _Complexity_ |       | O(n) time, O(1) space      |

### `custom()`

```python
custom(text: str) -> None
```

Emit a raw machine-code line, passed through to the encoder verbatim (aside from path-variable
expansion).

One command per line: split multi-line input before calling this.

| Parameter    | Type   | Description                                     |
| ------------ | ------ | ----------------------------------------------- |
| `text`       | `str`  | The machine-code line (unexpanded, UTF-8 text). |
| _Returns_    | `None` |                                                 |
| _Complexity_ |        | O(1) time, O(1) space                           |

### `custom_text()`

```python
custom_text(idx: int) -> str
```

Get the raw text of a Custom command.

**Raises:** `TypeError` — If the command is not a Custom command.

| Parameter    | Type  | Description                            |
| ------------ | ----- | -------------------------------------- |
| `idx`        | `int` | Command index.                         |
| _Returns_    | `str` | The unexpanded machine-code text line. |
| _Complexity_ |       | O(1) time, O(1) space                  |

### `cut_distance()`

```python
cut_distance() -> float
```

Compute the total cutting distance (excluding travel moves).

| Parameter    | Type    | Description               |
| ------------ | ------- | ------------------------- |
| _Returns_    | `float` | Total cut distance in mm. |
| _Complexity_ |         | O(n) time, O(1) space     |

### `distance()`

```python
distance() -> float
```

Compute the total distance of all commands.

| Parameter    | Type    | Description                |
| ------------ | ------- | -------------------------- |
| _Returns_    | `float` | Total path distance in mm. |
| _Complexity_ |         | O(n) time, O(1) space      |

### `distance_at()`

```python
distance_at(
    idx: int,
    last_point: Optional[tuple[float, float, float]] = None,
) -> float
```

Compute the distance traveled up to command *idx*.

| Parameter    | Type                                          | Description                       |
| ------------ | --------------------------------------------- | --------------------------------- |
| `idx`        | `int`                                         | Command index.                    |
| `last_point` | `Optional[tuple[float, float, float]] = None` | Optional starting point override. |
| _Returns_    | `float`                                       | Cumulative distance.              |
| _Complexity_ |                                               | O(1) time, O(1) space             |

### `dump()`

```python
dump() -> None
```

Print a human-readable dump of all commands.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(n) time, O(n) space |

### `dwell()`

```python
dwell(duration_ms: float) -> None
```

Pause execution for a given duration.

| Parameter     | Type    | Description                     |
| ------------- | ------- | ------------------------------- |
| `duration_ms` | `float` | Dwell duration in milliseconds. |
| _Returns_     | `None`  |                                 |
| _Complexity_  |         | O(1) time, O(1) space           |

### `dwell_duration()`

```python
dwell_duration(idx: int) -> float
```

Get the duration (milliseconds) of a Dwell command.

**Raises:** `TypeError` — If the command is not a Dwell.

| Parameter    | Type    | Description               |
| ------------ | ------- | ------------------------- |
| `idx`        | `int`   | Command index.            |
| _Returns_    | `float` | Duration in milliseconds. |
| _Complexity_ |         | O(1) time, O(1) space     |

### `encode()`

```python
encode(spec: convert.Encoder) -> convert.EncodeOutput
```

Encode this Ops sequence with an encoder.

**Raises:** `RuntimeError` — If the encoder fails.

| Parameter | Type                   | Description                                                                                                                                                                               |
| --------- | ---------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `spec`    | `convert.Encoder`      | An **raygeo.ops.convert.Encoder** wrapping the spec, whether it is one of raygeo's own specs or one provided by another extension module. The wrapper is the single entry point for both. |
| _Returns_ | `convert.EncodeOutput` | The encoder's **raygeo.ops.convert.EncodeOutput**.                                                                                                                                        |

### `endpoint()`

```python
endpoint(idx: int) -> tuple[float, float, float]
```

Get the endpoint coordinates of a moving command.

| Parameter    | Type                         | Description                          |
| ------------ | ---------------------------- | ------------------------------------ |
| `idx`        | `int`                        | Command index (negative = from end). |
| _Returns_    | `tuple[float, float, float]` | `(x, y, z)` tuple.                   |
| _Complexity_ |                              | O(1) time, O(1) space                |

### `estimate_command_times()`

```python
estimate_command_times(
    default_feed_rate: float = 1000.0,
    default_rapid_rate: float = 3000.0,
    acceleration: float = 1000.0,
) -> list[float]
```

Estimate the time of each individual command in the sequence.

Returns a list with one entry per command. Moving commands (MoveTo, LineTo, ArcTo, etc.) yield their
estimated execution time in seconds. Dwell commands yield their dwell duration in seconds. Other
non-moving commands (state changes, markers) yield 0.0.

| Parameter            | Type             | Description                                          |
| -------------------- | ---------------- | ---------------------------------------------------- |
| `default_feed_rate`  | `float = 1000.0` | Default feed rate (default 1000.0).                  |
| `default_rapid_rate` | `float = 3000.0` | Default rapid rate (default 3000.0).                 |
| `acceleration`       | `float = 1000.0` | Acceleration value (default 1000.0).                 |
| _Returns_            | `list[float]`    | List of estimated times in seconds, one per command. |
| _Complexity_         |                  | O(n) time, O(n) space                                |

### `estimate_time()`

```python
estimate_time(
    default_feed_rate: float = 1000.0,
    default_rapid_rate: float = 3000.0,
    acceleration: float = 1000.0,
) -> float
```

Estimate the total processing time for this sequence.

| Parameter            | Type             | Description                          |
| -------------------- | ---------------- | ------------------------------------ |
| `default_feed_rate`  | `float = 1000.0` | Default feed rate (default 1000.0).  |
| `default_rapid_rate` | `float = 3000.0` | Default rapid rate (default 3000.0). |
| `acceleration`       | `float = 1000.0` | Acceleration value (default 1000.0). |
| _Returns_            | `float`          | Estimated time in seconds.           |
| _Complexity_         |                  | O(n) time, O(1) space                |

### `extend()`

```python
extend(other: Optional[Ops]) -> None
```

Extend this Ops sequence with commands from another.

| Parameter    | Type            | Description                                 |
| ------------ | --------------- | ------------------------------------------- |
| `other`      | `Optional[Ops]` | The other Ops sequence (or None for no-op). |
| _Returns_    | `None`          |                                             |
| _Complexity_ |                 | O(n) time, O(n) space                       |

### `extra_axes()`

```python
extra_axes(idx: int) -> Optional[dict]
```

Get the extra axes data for a moving command.

| Parameter    | Type             | Description                                 |
| ------------ | ---------------- | ------------------------------------------- |
| `idx`        | `int`            | Command index.                              |
| _Returns_    | `Optional[dict]` | Dict mapping axis names to values, or None. |
| _Complexity_ |                  | O(1) time, O(1) space                       |

### `extract_range()`

```python
extract_range(start: int, end: int) -> Ops
```

Extract commands `[start, end)` into a new Ops.

| Parameter | Type  | Description |
| --------- | ----- | ----------- |
| `start`   | `int` |             |
| `end`     | `int` |             |
| _Returns_ | `Ops` |             |

### `find_index_at_time()`

```python
find_index_at_time(
    t: float,
    default_feed_rate: float = 1000.0,
    default_rapid_rate: float = 3000.0,
    acceleration: float = 1000.0,
) -> int
```

Find the command index in effect at simulated time *t* (seconds).

Returns the largest index whose cumulative execution time is \<= *t*, clamped to `[0, len-1]`.
Returns 0 for an empty ops or for times before the first command's completion.

| Parameter            | Type             | Description                              |
| -------------------- | ---------------- | ---------------------------------------- |
| `t`                  | `float`          | Simulated time in seconds.               |
| `default_feed_rate`  | `float = 1000.0` | Default feed rate (default 1000.0).      |
| `default_rapid_rate` | `float = 3000.0` | Default rapid rate (default 3000.0).     |
| `acceleration`       | `float = 1000.0` | Acceleration value (default 1000.0).     |
| _Returns_            | `int`            | The command index in effect at time *t*. |
| _Complexity_         |                  | O(n) time, O(n) space                    |

### `flip_ops()`

```python
flip_ops() -> Ops
```

Reverse the order of subpaths.

| Parameter    | Type  | Description                            |
| ------------ | ----- | -------------------------------------- |
| _Returns_    | `Ops` | A new Ops with subpath order reversed. |
| _Complexity_ |       | O(n) time, O(n) space                  |

### `frequency()`

```python
frequency(idx: int) -> int
```

Get the frequency of a SetFrequency command.

**Raises:** `TypeError` — If the command is not a SetFrequency.

| Parameter    | Type  | Description           |
| ------------ | ----- | --------------------- |
| `idx`        | `int` | Command index.        |
| _Returns_    | `int` | Frequency in Hz.      |
| _Complexity_ |       | O(1) time, O(1) space |

### `from_dict()`

```python
@classmethod from_dict(data: dict) -> Ops
```

Create an Ops sequence from a dictionary.

| Parameter    | Type   | Description                        |
| ------------ | ------ | ---------------------------------- |
| `data`       | `dict` | Dictionary as produced by to_dict. |
| _Returns_    | `Ops`  | A new `Ops` instance.              |
| _Complexity_ |        | O(n) time, O(n) space              |

### `from_geometry()`

```python
@classmethod from_geometry(geometry: geo.Geometry) -> Ops
```

Create an Ops sequence from a Geometry.

| Parameter    | Type           | Description              |
| ------------ | -------------- | ------------------------ |
| `geometry`   | `geo.Geometry` | The geometry to convert. |
| _Returns_    | `Ops`          | A new `Ops` instance.    |
| _Complexity_ |                | O(n) time, O(n) space    |

### `from_mask_lines()`

```python
from_mask_lines(
    mask: Any,
    pixels_per_mm: tuple[float, float],
    offset_x_mm: float,
    offset_y_mm: float,
    line_interval_mm: float,
    z: float = 0.0,
    angle: float = 0.0,
    scan_mode: scan.ScanMode = scan.ScanMode.SEGMENTED,
) -> Ops
```

Rasterise a binary mask into line-to commands (no power).

Similar to **from_mask_scan** but emits move-to/line-to commands with a Z offset instead of scan-to
with power values. Useful for simple contour or hatch patterns.

| Parameter          | Type                                      | Description                                                                         |
| ------------------ | ----------------------------------------- | ----------------------------------------------------------------------------------- |
| `mask`             | `Any`                                     | 2-D binary mask array.                                                              |
| `pixels_per_mm`    | `tuple[float, float]`                     | `(x, y)` pixel density in px/mm.                                                    |
| `offset_x_mm`      | `float`                                   | Global X offset in mm.                                                              |
| `offset_y_mm`      | `float`                                   | Global Y offset in mm.                                                              |
| `line_interval_mm` | `float`                                   | Spacing between scan lines in mm.                                                   |
| `z`                | `float = 0.0`                             | Z offset for the lines in mm.                                                       |
| `angle`            | `float = 0.0`                             | Scan angle in degrees.                                                              |
| `scan_mode`        | `scan.ScanMode = scan.ScanMode.SEGMENTED` | `ScanMode.SEGMENTED` or `ScanMode.FULL_SWEEP`.                                      |
| _Returns_          | `Ops`                                     | A new **Ops** container.                                                            |
| _Complexity_       |                                           | O(h * w + n * p) where h, w = image dimensions, n = scan lines, p = pixels per line |

### `from_mask_scan()`

```python
from_mask_scan(
    mask: Any,
    pixels_per_mm: tuple[float, float],
    offset_x_mm: float,
    offset_y_mm: float,
    line_interval_mm: float,
    step_power: float = 1.0,
    angle: float = 0.0,
    scan_mode: scan.ScanMode = scan.ScanMode.SEGMENTED,
    dot_width_correction_mm: float = 0.0,
) -> Ops
```

Rasterise a binary mask into scan-to commands.

Generates scan lines covering the mask's bounding box, samples the mask along each line, and emits
move-to/scan-to commands for each non-zero segment (or the full sweep).

| Parameter                 | Type                                      | Description                                                                                                                                         |
| ------------------------- | ----------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `mask`                    | `Any`                                     | 2-D binary mask array.                                                                                                                              |
| `pixels_per_mm`           | `tuple[float, float]`                     | `(x, y)` pixel density in px/mm.                                                                                                                    |
| `offset_x_mm`             | `float`                                   | Global X offset in mm.                                                                                                                              |
| `offset_y_mm`             | `float`                                   | Global Y offset in mm.                                                                                                                              |
| `line_interval_mm`        | `float`                                   | Spacing between scan lines in mm.                                                                                                                   |
| `step_power`              | `float = 1.0`                             | Power value (0-1) for exposed pixels.                                                                                                               |
| `angle`                   | `float = 0.0`                             | Scan angle in degrees.                                                                                                                              |
| `scan_mode`               | `scan.ScanMode = scan.ScanMode.SEGMENTED` | `ScanMode.SEGMENTED` or `ScanMode.FULL_SWEEP`.                                                                                                      |
| `dot_width_correction_mm` | `float = 0.0`                             | Shortens laser firing by this distance at each end of every engraved run, compensating for the laser spot's physical width. Geometry is unaffected. |
| _Returns_                 | `Ops`                                     | A new **Ops** container.                                                                                                                            |
| _Complexity_              |                                           | O(h * w + n * p) where h, w = image dimensions, n = scan lines, p = pixels per line                                                                 |

### `from_multi_pass_image()`

```python
from_multi_pass_image(
    gray_image: Any,
    pixels_per_mm: tuple[float, float],
    offset_x_mm: float,
    offset_y_mm: float,
    line_interval_mm: float,
    num_depth_levels: int,
    z_step_down: float,
    angle: float = 0.0,
    angle_increment: float = 0.0,
    scan_mode: scan.ScanMode = scan.ScanMode.SEGMENTED,
) -> Ops
```

Rasterise a grayscale image as multiple Z-depth passes.

Decomposes the grayscale image into *num_depth_levels* layers by depth-slicing, then rasterises each
layer with a progressive Z offset and optional per-pass angle increment.

| Parameter          | Type                                      | Description                                                                                           |
| ------------------ | ----------------------------------------- | ----------------------------------------------------------------------------------------------------- |
| `gray_image`       | `Any`                                     | 2-D grayscale image (0 = black, 255 = white).                                                         |
| `pixels_per_mm`    | `tuple[float, float]`                     | `(x, y)` pixel density in px/mm.                                                                      |
| `offset_x_mm`      | `float`                                   | Global X offset in mm.                                                                                |
| `offset_y_mm`      | `float`                                   | Global Y offset in mm.                                                                                |
| `line_interval_mm` | `float`                                   | Spacing between scan lines in mm.                                                                     |
| `num_depth_levels` | `int`                                     | Number of depth layers to produce.                                                                    |
| `z_step_down`      | `float`                                   | Z decrement per depth layer in mm.                                                                    |
| `angle`            | `float = 0.0`                             | Initial scan angle in degrees.                                                                        |
| `angle_increment`  | `float = 0.0`                             | Angle added per depth layer in degrees.                                                               |
| `scan_mode`        | `scan.ScanMode = scan.ScanMode.SEGMENTED` | `ScanMode.SEGMENTED` or `ScanMode.FULL_SWEEP`.                                                        |
| _Returns_          | `Ops`                                     | A new **Ops** container.                                                                              |
| _Complexity_       |                                           | O(d * (h * w + n * p)) where d = depth levels, h, w = image dims, n = scan lines, p = pixels per line |

### `from_numpy_arrays()`

```python
@classmethod from_numpy_arrays(arrays: dict) -> Ops
```

Create an Ops sequence from numpy arrays.

| Parameter    | Type   | Description                                |
| ------------ | ------ | ------------------------------------------ |
| `arrays`     | `dict` | Dictionary as produced by to_numpy_arrays. |
| _Returns_    | `Ops`  | A new `Ops` instance.                      |
| _Complexity_ |        | O(n) time, O(n) space                      |

### `from_polyline()`

```python
from_polyline(
    points: Sequence[tuple[float, float, float]],
    move_first: bool = True,
    state: Optional[state.State] = None,
) -> Ops
```

Build an Ops sequence from a 3-D polyline.

When *move_first* is `True` the first point is emitted as a MoveTo and subsequent points as LineTo.
When *move_first* is `False` every point is emitted as a LineTo (useful for appending a polyline to
an in-progress cut).

When *state* is provided, its commands (power, feed rate, etc.) are applied before the polyline
points.

| Parameter    | Type                                   | Description                                      |
| ------------ | -------------------------------------- | ------------------------------------------------ |
| `points`     | `Sequence[tuple[float, float, float]]` | List of `(x, y, z)` tuples.                      |
| `move_first` | `bool = True`                          | Whether to emit the first point as a MoveTo.     |
| `state`      | `Optional[state.State] = None`         | Optional machine state to apply before the path. |
| _Returns_    | `Ops`                                  | A new `Ops` instance.                            |
| _Complexity_ |                                        | O(n) where n = number of points                  |

![Ops.from_polyline with move_first=True vs move_first=False](images/ops-polyline-to-ops.png)

*Ops.from_polyline with move_first=True vs move_first=False*

### `from_power_modulated_image()`

```python
from_power_modulated_image(
    gray_image: Any,
    alpha: Any,
    pixels_per_mm: tuple[float, float],
    offset_x_mm: float,
    offset_y_mm: float,
    line_interval_mm: float,
    sample_interval_mm: float,
    min_power: float = 0.0,
    max_power: float = 1.0,
    step_power: float = 1.0,
    num_power_levels: int = 256,
    angle: float = 0.0,
    scan_mode: scan.ScanMode = scan.ScanMode.SEGMENTED,
    dot_width_correction_mm: float = 0.0,
) -> Ops
```

Rasterise a grayscale image with power-modulated scans.

Samples the image along scan lines and computes per-pixel power values from the grayscale intensity
and alpha channel, then emits move-to/scan-to commands with the modulated power.

| Parameter                 | Type                                      | Description                                                                                                                                         |
| ------------------------- | ----------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------- |
| `gray_image`              | `Any`                                     | 2-D grayscale image (0 = black, 255 = white).                                                                                                       |
| `alpha`                   | `Any`                                     | 2-D alpha mask (0 = transparent/no emission).                                                                                                       |
| `pixels_per_mm`           | `tuple[float, float]`                     | `(x, y)` pixel density in px/mm.                                                                                                                    |
| `offset_x_mm`             | `float`                                   | Global X offset in mm.                                                                                                                              |
| `offset_y_mm`             | `float`                                   | Global Y offset in mm.                                                                                                                              |
| `line_interval_mm`        | `float`                                   | Spacing between scan lines in mm.                                                                                                                   |
| `sample_interval_mm`      | `float`                                   | Output sample spacing in mm.                                                                                                                        |
| `min_power`               | `float = 0.0`                             | Minimum power fraction (for white pixels).                                                                                                          |
| `max_power`               | `float = 1.0`                             | Maximum power fraction (for black pixels).                                                                                                          |
| `step_power`              | `float = 1.0`                             | Global power multiplier.                                                                                                                            |
| `num_power_levels`        | `int = 256`                               | Number of quantised power levels.                                                                                                                   |
| `angle`                   | `float = 0.0`                             | Scan angle in degrees.                                                                                                                              |
| `scan_mode`               | `scan.ScanMode = scan.ScanMode.SEGMENTED` | `ScanMode.SEGMENTED` or `ScanMode.FULL_SWEEP`.                                                                                                      |
| `dot_width_correction_mm` | `float = 0.0`                             | Shortens laser firing by this distance at each end of every engraved run, compensating for the laser spot's physical width. Geometry is unaffected. |
| _Returns_                 | `Ops`                                     | A new **Ops** container.                                                                                                                            |
| _Complexity_              |                                           | O(h * w + n * p) where h, w = image dimensions, n = scan lines, p = pixels per line                                                                 |

### `get_cumulative_time_at()`

```python
get_cumulative_time_at(
    idx: int,
    default_feed_rate: float = 1000.0,
    default_rapid_rate: float = 3000.0,
    acceleration: float = 1000.0,
) -> float
```

Cumulative simulated time (seconds) up to and including command *idx*.

Out-of-range indices clamp to the nearest valid command; empty ops yield 0.0.

| Parameter            | Type             | Description                           |
| -------------------- | ---------------- | ------------------------------------- |
| `idx`                | `int`            | Command index.                        |
| `default_feed_rate`  | `float = 1000.0` | Default feed rate (default 1000.0).   |
| `default_rapid_rate` | `float = 3000.0` | Default rapid rate (default 3000.0).  |
| `acceleration`       | `float = 1000.0` | Acceleration value (default 1000.0).  |
| _Returns_            | `float`          | Cumulative simulated time in seconds. |
| _Complexity_         |                  | O(n) time, O(n) space                 |

### `get_frame()`

```python
get_frame(
    power: Optional[float] = None,
    feed_rate: Optional[float] = None,
) -> Ops
```

Extract a frame (first and last endpoints) from the sequence.

| Parameter    | Type                     | Description                                      |
| ------------ | ------------------------ | ------------------------------------------------ |
| `power`      | `Optional[float] = None` | Laser power value (0.0 to 1.0).                  |
| `feed_rate`  | `Optional[float] = None` | Optional feed rate to set on the frame commands. |
| _Returns_    | `Ops`                    | A new Ops containing only the frame endpoints.   |
| _Complexity_ |                          | O(n) time, O(n) space                            |

### `get_frame_outline()`

```python
get_frame_outline(
    include_zero_power: bool = False,
) -> list[tuple[float, float]]
```

The convex outline of the cutting moves, as a closed polygon.

Curves are linearised. Travel moves are left out, and cutting moves at zero power (e.g. overscan
lead-ins and lead-outs) are ignored unless *include_zero_power* is set. Scanlines contribute only
the span that carries power. The hull is simplified and then grown by the simplification tolerance,
so the outline stays a handful of corners without cutting into the design.

| Parameter            | Type                        | Description                                                                          |
| -------------------- | --------------------------- | ------------------------------------------------------------------------------------ |
| `include_zero_power` | `bool = False`              | Include moves issued at zero power (default False).                                  |
| _Returns_            | `list[tuple[float, float]]` | The outline as closed `(x, y)` corners, or an empty list when the cuts have no area. |
| _Complexity_         |                             | O(n log n) time, O(n) space                                                          |

### `group_by_auxiliary_state()`

```python
group_by_auxiliary_state() -> list[Ops]
```

Group contiguous commands with the same auxiliary state into separate Ops sequences.

Groups by continuity of auxiliary state (coolant, air_assist, head_coolant) only. For full
parameter-regime grouping, use **OpsSection.state_blocks** with `StateBlockStart`/`StateBlockEnd`
markers.

| Parameter    | Type        | Description                                                    |
| ------------ | ----------- | -------------------------------------------------------------- |
| _Returns_    | `list[Ops]` | A list of Ops sequences grouped by auxiliary state continuity. |
| _Complexity_ |             | O(n) time, O(n) space                                          |

### `head_coolant()`

```python
head_coolant(idx: int) -> state.HeadCoolantMode
```

Get the head coolant mode from a SetHeadCoolant command.

**Raises:** `TypeError` — If the command is not a SetHeadCoolant.

| Parameter    | Type                    | Description            |
| ------------ | ----------------------- | ---------------------- |
| `idx`        | `int`                   | Command index.         |
| _Returns_    | `state.HeadCoolantMode` | The head coolant mode. |
| _Complexity_ |                         | O(1) time, O(1) space  |

### `head_uid()`

```python
head_uid(idx: int) -> str
```

Get the head UID from a SetHead command.

**Raises:** `TypeError` — If the command is not a SetHead.

| Parameter    | Type  | Description           |
| ------------ | ----- | --------------------- |
| `idx`        | `int` | Command index.        |
| _Returns_    | `str` | The head identifier.  |
| _Complexity_ |       | O(1) time, O(1) space |

### `heap_size()`

```python
heap_size() -> int
```

Estimated heap-allocated bytes for this Ops instance (commands Vec buffer + scanline power data).

| Parameter    | Type  | Description                           |
| ------------ | ----- | ------------------------------------- |
| _Returns_    | `int` | Estimated heap memory usage in bytes. |
| _Complexity_ |       | O(n) time, O(1) space                 |

### `indices_of()`

```python
indices_of(ct: types.CommandType) -> list[int]
```

Return all indices where the command type matches *ct*.

| Parameter    | Type                | Description                        |
| ------------ | ------------------- | ---------------------------------- |
| `ct`         | `types.CommandType` | The **CommandType** to search for. |
| _Returns_    | `list[int]`         | List of matching command indices.  |
| _Complexity_ |                     | O(n) time, O(n) space              |

### `inspect()`

```python
inspect(idx: int) -> CommandInfo
```

Return detailed information about a single command.

| Parameter    | Type          | Description                                                 |
| ------------ | ------------- | ----------------------------------------------------------- |
| `idx`        | `int`         | The command index.                                          |
| _Returns_    | `CommandInfo` | A CommandInfo object with type, endpoint, state, axes, etc. |
| _Complexity_ |               | O(1) time, O(1) space                                       |

### `is_cutting()`

```python
is_cutting(idx: int) -> bool
```

Check whether the command at *idx* is a cutting move.

| Parameter    | Type   | Description                            |
| ------------ | ------ | -------------------------------------- |
| `idx`        | `int`  | Command index.                         |
| _Returns_    | `bool` | True if the command is a cutting move. |
| _Complexity_ |        | O(1) time, O(1) space                  |

### `is_empty()`

```python
is_empty() -> bool
```

Check if the ops sequence is empty.

| Parameter    | Type   | Description                       |
| ------------ | ------ | --------------------------------- |
| _Returns_    | `bool` | `True` if the container is empty. |
| _Complexity_ |        | O(1) time, O(1) space             |

### `is_marker()`

```python
is_marker(idx: int) -> bool
```

Check whether the command at *idx* is a marker command.

| Parameter    | Type   | Description                                                              |
| ------------ | ------ | ------------------------------------------------------------------------ |
| `idx`        | `int`  | Command index.                                                           |
| _Returns_    | `bool` | True if the command is a structural marker (JobStart, LayerStart, etc.). |
| _Complexity_ |        | O(1) time, O(1) space                                                    |

### `is_scanline()`

```python
is_scanline(idx: int) -> bool
```

Check whether the command at *idx* is a scanline command.

| Parameter    | Type   | Description                                      |
| ------------ | ------ | ------------------------------------------------ |
| `idx`        | `int`  | Command index.                                   |
| _Returns_    | `bool` | True if the command is a ScanLine power command. |
| _Complexity_ |        | O(1) time, O(1) space                            |

### `is_state()`

```python
is_state(idx: int) -> bool
```

Check whether the command at *idx* is a state command.

| Parameter    | Type   | Description                                 |
| ------------ | ------ | ------------------------------------------- |
| `idx`        | `int`  | Command index.                              |
| _Returns_    | `bool` | True if the command modifies machine state. |
| _Complexity_ |        | O(1) time, O(1) space                       |

### `is_travel()`

```python
is_travel(idx: int) -> bool
```

Check whether the command at *idx* is a travel (non-cutting) move.

| Parameter    | Type   | Description                           |
| ------------ | ------ | ------------------------------------- |
| `idx`        | `int`  | Command index.                        |
| _Returns_    | `bool` | True if the command is a travel move. |
| _Complexity_ |        | O(1) time, O(1) space                 |

### `job_end()`

```python
job_end() -> None
```

Mark the end of a job.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(1) time, O(1) space |

### `job_start()`

```python
job_start() -> None
```

Mark the start of a job.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(1) time, O(1) space |

### `layer_end()`

```python
layer_end(layer_uid: str) -> None
```

Mark the end of a layer.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| `layer_uid`  | `str`  | The layer identifier. |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(1) time, O(1) space |

### `layer_start()`

```python
layer_start(layer_uid: str) -> None
```

Mark the start of a layer.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| `layer_uid`  | `str`  | The layer identifier. |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(1) time, O(1) space |

### `layer_uid()`

```python
layer_uid(idx: int) -> str
```

Get the layer UID from a LayerStart or LayerEnd command.

**Raises:** `TypeError` — If the command is not a Layer command.

| Parameter    | Type  | Description           |
| ------------ | ----- | --------------------- |
| `idx`        | `int` | Command index.        |
| _Returns_    | `str` | The layer identifier. |
| _Complexity_ |       | O(1) time, O(1) space |

### `len()`

```python
len() -> int
```

Return the number of commands.

| Parameter    | Type  | Description                          |
| ------------ | ----- | ------------------------------------ |
| _Returns_    | `int` | Number of commands in the container. |
| _Complexity_ |       | O(1) time, O(1) space                |

### `line_to()`

```python
line_to(
    x: float,
    y: float,
    z: float = 0.0,
    extra: Optional[dict] = None,
) -> None
```

Add a cutting line to the given coordinates.

| Parameter    | Type                    | Description                         |
| ------------ | ----------------------- | ----------------------------------- |
| `x`          | `float`                 | X coordinate.                       |
| `y`          | `float`                 | Y coordinate.                       |
| `z`          | `float = 0.0`           | Z coordinate (default 0.0).         |
| `extra`      | `Optional[dict] = None` | Optional dict of extra axis values. |
| _Returns_    | `None`                  |                                     |
| _Complexity_ |                         | O(1) time, O(1) space               |

### `linearize()`

```python
linearize(idx: int, start_point: tuple[float, float, float]) -> Ops
```

Decompose a curved command into linear segments.

**Raises:** `TypeError` — If the command at idx is not a curve or line type.

| Parameter     | Type                         | Description                                       |
| ------------- | ---------------------------- | ------------------------------------------------- |
| `idx`         | `int`                        | Index of the command to linearize.                |
| `start_point` | `tuple[float, float, float]` | The `(x, y, z)` start point of the curve.         |
| _Returns_     | `Ops`                        | A new Ops containing the linearized sub-commands. |
| _Complexity_  |                              | O(n) time, O(n) space                             |

### `linearize_all()`

```python
linearize_all() -> None
```

Replace all curved commands with linear approximations in-place.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(n) time, O(n) space |

### `linearize_arcs()`

```python
linearize_arcs() -> None
```

Replace only arc commands with linear approximations.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(n) time, O(n) space |

### `linearize_curves()`

```python
linearize_curves() -> None
```

Replace only bezier and quadratic bezier curves with linear approximations.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(n) time, O(n) space |

### `merge_overlapping_lines()`

```python
merge_overlapping_lines(tolerance: float) -> None
```

Merge overlapping line segments across all paths.

Detects line segments that are collinear and overlapping and replaces the covered sub-segments with
travel moves to avoid cutting the same line twice.

| Parameter    | Type    | Description                                       |
| ------------ | ------- | ------------------------------------------------- |
| `tolerance`  | `float` | Maximum distance for considering lines collinear. |
| _Returns_    | `None`  |                                                   |
| _Complexity_ |         | O(n log n) average time, O(n) space               |

![Line merging before and after](images/ops-transform-merge-lines-merge-lines.png)

*Line merging before and after*

### `mesh_correction()`

```python
mesh_correction(
    x0: float,
    y0: float,
    dx: float,
    dy: float,
    heights: numpy.NDArray[numpy.float64],
    z_offset: float = 0.0,
    subdivide: bool = False,
) -> None
```

Warp every moving command's Z onto a probed bed height map.

The height at each command's XY position is bilinearly interpolated from *heights* and added to its
Z, together with *z_offset*. This covers travel moves as well as cutting moves. Coordinates outside
the grid are clamped to the nearest edge sample. Arcs keep their shape (a corrected arc becomes a
helical arc), and bezier control points are corrected at their own XY positions.

| Parameter    | Type                           | Description                                                                                               |
| ------------ | ------------------------------ | --------------------------------------------------------------------------------------------------------- |
| `x0`         | `float`                        | X coordinate of the first grid column.                                                                    |
| `y0`         | `float`                        | Y coordinate of the first grid row.                                                                       |
| `dx`         | `float`                        | Grid column spacing in millimetres.                                                                       |
| `dy`         | `float`                        | Grid row spacing in millimetres.                                                                          |
| `heights`    | `numpy.NDArray[numpy.float64]` | 2-D float64 array of shape `(ny, nx)`; `heights[j, i]` is the surface height at `(x0 + i*dx, y0 + j*dy)`. |
| `z_offset`   | `float = 0.0`                  | Constant Z added on top of every sampled height.                                                          |
| `subdivide`  | `bool = False`                 | Split straight cutting moves where they cross a grid line, so Z follows the map between grid points.      |
| _Returns_    | `None`                         |                                                                                                           |
| _Complexity_ |                                | O(n) time, O(n) extra space                                                                               |

![A flat toolpath warped onto a bed height map so the focal point tracks the wavy surface](images/ops-transform-mesh-correction-mesh-correction-example.png)

*A flat toolpath warped onto a bed height map so the focal point tracks the wavy surface*

![Splitting long cuts at grid lines makes Z follow the hill that a straight cut misses](images/ops-transform-mesh-correction-mesh-correction-subdivide-example.png)

*Splitting long cuts at grid lines makes Z follow the hill that a straight cut misses*

### `move_to()`

```python
move_to(
    x: float,
    y: float,
    z: float = 0.0,
    extra: Optional[dict] = None,
) -> None
```

Add a rapid (non-cutting) move to the given coordinates.

| Parameter    | Type                    | Description                         |
| ------------ | ----------------------- | ----------------------------------- |
| `x`          | `float`                 | X coordinate.                       |
| `y`          | `float`                 | Y coordinate.                       |
| `z`          | `float = 0.0`           | Z coordinate (default 0.0).         |
| `extra`      | `Optional[dict] = None` | Optional dict of extra axis values. |
| _Returns_    | `None`                  |                                     |
| _Complexity_ |                         | O(1) time, O(1) space               |

### `ops_section_end()`

```python
ops_section_end(
    section_type: types.SectionType,
    *,
    raster_mode: Optional[types.RasterMode] = None,
) -> None
```

Mark the end of an ops section.

**Raises:** `ValueError` — If section_type is RasterFill without a raster_mode,

```
or VectorOutline with a raster_mode.
```

| Parameter      | Type                         | Description           |
| -------------- | ---------------------------- | --------------------- |
| `section_type` | `types.SectionType`          | The type of section.  |
| `raster_mode`  | `Optional[types.RasterMode]` | Optional raster mode. |
| _Returns_      | `None`                       |                       |
| _Complexity_   |                              | O(1) time, O(1) space |

### `ops_section_start()`

```python
ops_section_start(
    section_type: types.SectionType,
    workpiece_uid: str,
    *,
    raster_mode: Optional[types.RasterMode] = None,
) -> None
```

Mark the start of an ops section.

**Raises:** `ValueError` — If section_type is RasterFill without a raster_mode,

```
or VectorOutline with a raster_mode.
```

| Parameter       | Type                         | Description               |
| --------------- | ---------------------------- | ------------------------- |
| `section_type`  | `types.SectionType`          | The type of section.      |
| `workpiece_uid` | `str`                        | The workpiece identifier. |
| `raster_mode`   | `Optional[types.RasterMode]` | Optional raster mode.     |
| _Returns_       | `None`                       |                           |
| _Complexity_    |                              | O(1) time, O(1) space     |

### `optimize_travel()`

```python
optimize_travel(
    allow_flip: bool = True,
    preserve_first: bool = False,
    preserve_order: Sequence[str] = [],
    progress_cb: Optional[Any] = None,
    best_start_point: bool = False,
    prefer_corners: bool = False,
    reorder_scanlines: bool = False,
) -> None
```

Optimize travel distance by reordering segments.

Performs two-level optimization: workpiece-level reordering (when workpiece markers are present) and
segment-level nearest-neighbor + 2-opt refinement.

| Parameter           | Type                   | Description                                                                                                                                                                                                                                                                                                              |
| ------------------- | ---------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `allow_flip`        | `bool = True`          | Whether to allow flipping subpaths.                                                                                                                                                                                                                                                                                      |
| `preserve_first`    | `bool = False`         | Keep the first workpiece in place.                                                                                                                                                                                                                                                                                       |
| `preserve_order`    | `Sequence[str] = []`   | Workpiece UIDs whose order to preserve.                                                                                                                                                                                                                                                                                  |
| `progress_cb`       | `Optional[Any] = None` | Optional callable(progress, message).                                                                                                                                                                                                                                                                                    |
| `best_start_point`  | `bool = False`         | Rotate closed paths so they are entered at the vertex nearest the current head position.                                                                                                                                                                                                                                 |
| `prefer_corners`    | `bool = False`         | With *best_start_point*, restrict the candidate start vertices of a closed path to its corners.                                                                                                                                                                                                                          |
| `reorder_scanlines` | `bool = False`         | When true, raster scan-line runs participate in the reorder like ordinary cut segments. Defaults to false: raster rows keep their emission order, because reordering them makes the machine reverse and hop its Y axis between rows, and the backlash of every reversal displaces the rows enough to show up as banding. |
| _Returns_           | `None`                 |                                                                                                                                                                                                                                                                                                                          |
| _Complexity_        |                        | O(n²) average time, O(n) space                                                                                                                                                                                                                                                                                           |

![Travel path before and after optimization](images/ops-transform-optimize-optimize-travel.png)

*Travel path before and after optimization*

### `power()`

```python
power(idx: int) -> float
```

Get the power level of a SetPower command.

**Raises:** `TypeError` — If the command is not a SetPower.

| Parameter    | Type    | Description                      |
| ------------ | ------- | -------------------------------- |
| `idx`        | `int`   | Command index.                   |
| _Returns_    | `float` | Power level (0.0–1.0 typically). |
| _Complexity_ |         | O(1) time, O(1) space            |

### `power_mode()`

```python
power_mode(idx: int) -> state.PowerMode
```

Get the power mode from a SetPowerMode command.

**Raises:** `TypeError` — If the command is not a SetPowerMode.

| Parameter    | Type              | Description           |
| ------------ | ----------------- | --------------------- |
| `idx`        | `int`             | Command index.        |
| _Returns_    | `state.PowerMode` | The power mode.       |
| _Complexity_ |                   | O(1) time, O(1) space |

### `powered_rect()`

```python
powered_rect() -> tuple[float, float, float, float]
```

Compute the bounding rectangle of the powered geometry.

Excludes travel moves, moves issued at zero power (e.g. overscan lead-in/lead-out) and zero-power
pixels on scanlines, so the result is the envelope of the geometry that actually affects the
material.

| Parameter    | Type                                | Description                     |
| ------------ | ----------------------------------- | ------------------------------- |
| _Returns_    | `tuple[float, float, float, float]` | `(x_min, y_min, x_max, y_max)`. |
| _Complexity_ |                                     | O(n) time, O(1) space           |

### `preload_state()`

```python
preload_state() -> None
```

Pre-compute and store the accumulated state at each moving command.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(n) time, O(n) space |

### `pulse_width()`

```python
pulse_width(idx: int) -> float
```

Get the pulse width of a SetPulseWidth command.

**Raises:** `TypeError` — If the command is not a SetPulseWidth.

| Parameter    | Type    | Description                  |
| ------------ | ------- | ---------------------------- |
| `idx`        | `int`   | Command index.               |
| _Returns_    | `float` | Pulse width in microseconds. |
| _Complexity_ |         | O(1) time, O(1) space        |

### `quadratic_bezier_params()`

```python
quadratic_bezier_params(idx: int) -> tuple[float, float, float]
```

Get the quadratic bezier control point.

**Raises:** `TypeError` — If the command is not a QuadraticBezierTo.

| Parameter    | Type                         | Description                   |
| ------------ | ---------------------------- | ----------------------------- |
| `idx`        | `int`                        | Command index.                |
| _Returns_    | `tuple[float, float, float]` | `(cx, cy, cz)` control point. |
| _Complexity_ |                              | O(1) time, O(1) space         |

### `quadratic_bezier_to()`

```python
quadratic_bezier_to(
    control: tuple[float, float, float],
    end: tuple[float, float, float],
    extra: Optional[dict] = None,
) -> None
```

Add a quadratic bezier curve to the given endpoint.

| Parameter    | Type                         | Description                         |
| ------------ | ---------------------------- | ----------------------------------- |
| `control`    | `tuple[float, float, float]` | Control point `(x, y, z)`.          |
| `end`        | `tuple[float, float, float]` | End point `(x, y, z)`.              |
| `extra`      | `Optional[dict] = None`      | Optional dict of extra axis values. |
| _Returns_    | `None`                       |                                     |
| _Complexity_ |                              | O(1) time, O(1) space               |

### `rate()`

```python
rate(idx: int) -> int
```

Get the feed/rapid rate from a SetFeedRate or SetRapidRate command.

**Raises:** `TypeError` — If the command is not a rate command.

| Parameter    | Type  | Description           |
| ------------ | ----- | --------------------- |
| `idx`        | `int` | Command index.        |
| _Returns_    | `int` | Rate in mm/min.       |
| _Complexity_ |       | O(1) time, O(1) space |

### `rect()`

```python
rect(include_travel: bool = False) -> tuple[float, float, float, float]
```

Compute the bounding rectangle of all commands.

| Parameter        | Type                                | Description                                      |
| ---------------- | ----------------------------------- | ------------------------------------------------ |
| `include_travel` | `bool = False`                      | Whether to include travel moves (default False). |
| _Returns_        | `tuple[float, float, float, float]` | `(x_min, y_min, x_max, y_max)`.                  |
| _Complexity_     |                                     | O(n) time, O(1) space                            |

### `replace_all()`

```python
replace_all(source: Ops) -> None
```

Replace all commands in this sequence with those from another.

| Parameter    | Type   | Description              |
| ------------ | ------ | ------------------------ |
| `source`     | `Ops`  | The source Ops sequence. |
| _Returns_    | `None` |                          |
| _Complexity_ |        | O(n) time, O(n) space    |

### `replace_with()`

```python
replace_with(source: Ops) -> None
```

Replace the internal buffer of this sequence with a copy from another.

| Parameter    | Type   | Description              |
| ------------ | ------ | ------------------------ |
| `source`     | `Ops`  | The source Ops sequence. |
| _Returns_    | `None` |                          |
| _Complexity_ |        | O(n) time, O(n) space    |

### `rotate()`

```python
rotate(angle_deg: float, cx: float, cy: float) -> None
```

Rotate all coordinates around a pivot point.

| Parameter    | Type    | Description                |
| ------------ | ------- | -------------------------- |
| `angle_deg`  | `float` | Rotation angle in degrees. |
| `cx`         | `float` | Pivot X coordinate.        |
| `cy`         | `float` | Pivot Y coordinate.        |
| _Returns_    | `None`  |                            |
| _Complexity_ |         | O(n) time, O(1) space      |

### `scale()`

```python
scale(sx: float, sy: float, sz: float = 1.0) -> None
```

Scale all coordinates by the given factors.

| Parameter    | Type          | Description                   |
| ------------ | ------------- | ----------------------------- |
| `sx`         | `float`       | X scale factor.               |
| `sy`         | `float`       | Y scale factor.               |
| `sz`         | `float = 1.0` | Z scale factor (default 1.0). |
| _Returns_    | `None`        |                               |
| _Complexity_ |               | O(n) time, O(1) space         |

### `scan_to()`

```python
scan_to(
    x: float,
    y: float,
    z: float = 0.0,
    power_values: Optional[Sequence[int]] = None,
    extra: Optional[dict] = None,
) -> None
```

Add a scan-line move with per-pixel power values.

| Parameter      | Type                             | Description                            |
| -------------- | -------------------------------- | -------------------------------------- |
| `x`            | `float`                          | End X coordinate.                      |
| `y`            | `float`                          | End Y coordinate.                      |
| `z`            | `float = 0.0`                    | End Z coordinate (default 0.0).        |
| `power_values` | `Optional[Sequence[int]] = None` | Optional per-pixel 8-bit power values. |
| `extra`        | `Optional[dict] = None`          | Optional dict of extra axis values.    |
| _Returns_      | `None`                           |                                        |
| _Complexity_   |                                  | O(1) time, O(1) space                  |

### `scanline_bbox()`

```python
scanline_bbox() -> Optional[tuple[float, float, float, float]]
```

Compute the 2D bounding box of all ScanLine commands.

Returns `None` if there are no scanlines. Otherwise returns `(min_x, min_y, width, height)` using
visual endpoints.

| Parameter | Type                                          | Description |
| --------- | --------------------------------------------- | ----------- |
| _Returns_ | `Optional[tuple[float, float, float, float]]` |             |

### `scanline_data()`

```python
scanline_data(idx: int) -> bytes
```

Get the raw scanline power data for a scanline command.

| Parameter    | Type    | Description                       |
| ------------ | ------- | --------------------------------- |
| `idx`        | `int`   | Command index.                    |
| _Returns_    | `bytes` | Raw bytes of scanline power data. |
| _Complexity_ |         | O(1) time, O(1) space             |

### `section_content()`

```python
section_content(section: OpsSection) -> Ops
```

Extract the commands belonging to a section.

| Parameter    | Type         | Description                                            |
| ------------ | ------------ | ------------------------------------------------------ |
| `section`    | `OpsSection` | The OpsSection to extract.                             |
| _Returns_    | `Ops`        | A new Ops containing only the content of that section. |
| _Complexity_ |              | O(n) time, O(n) space                                  |

### `section_params()`

```python
section_params(
    idx: int,
) -> tuple[types.SectionType, Optional[str], Optional[types.RasterMode]]
```

Get the section type, optional workpiece UID, and optional raster mode from an OpsSection command.

**Raises:** `TypeError` — If the command is not an OpsSectionStart or OpsSectionEnd.

| Parameter    | Type                                                                  | Description                                           |
| ------------ | --------------------------------------------------------------------- | ----------------------------------------------------- |
| `idx`        | `int`                                                                 | Command index.                                        |
| _Returns_    | `tuple[types.SectionType, Optional[str], Optional[types.RasterMode]]` | `(SectionType, Optional[str], Optional[RasterMode])`. |
| _Complexity_ |                                                                       | O(1) time, O(1) space                                 |

### `section_ranges()`

```python
section_ranges() -> list[OpsSectionRange]
```

Return the section ranges of the ops as index ranges.

Similar to **sections** but returns contiguous index ranges instead of individual index lists.

| Parameter    | Type                    | Description                      |
| ------------ | ----------------------- | -------------------------------- |
| _Returns_    | `list[OpsSectionRange]` | List of OpsSectionRange objects. |
| _Complexity_ |                         | O(n) time, O(n) space            |

### `sections()`

```python
sections() -> list[OpsSection]
```

Return the logical sections of the ops.

Sections are delimited by `OpsSectionStart`/`OpsSectionEnd` markers and group commands into
vector-outline and raster-fill portions.

| Parameter    | Type               | Description                 |
| ------------ | ------------------ | --------------------------- |
| _Returns_    | `list[OpsSection]` | List of OpsSection objects. |
| _Complexity_ |                    | O(n) time, O(n) space       |

### `sections_by_mode()`

```python
sections_by_mode(raster_mode: types.RasterMode) -> list[OpsSection]
```

Return sections matching a given raster mode.

| Parameter     | Type               | Description                          |
| ------------- | ------------------ | ------------------------------------ |
| `raster_mode` | `types.RasterMode` | The RasterMode to filter by.         |
| _Returns_     | `list[OpsSection]` | List of matching OpsSection objects. |
| _Complexity_  |                    | O(n) time, O(n) space                |

### `sections_by_type()`

```python
sections_by_type(section_type: types.SectionType) -> list[OpsSection]
```

Return sections matching a given section type.

| Parameter      | Type                | Description                          |
| -------------- | ------------------- | ------------------------------------ |
| `section_type` | `types.SectionType` | The SectionType to filter by.        |
| _Returns_      | `list[OpsSection]`  | List of matching OpsSection objects. |
| _Complexity_   |                     | O(n) time, O(n) space                |

### `segment_indices()`

```python
segment_indices() -> list[list[int]]
```

Return index ranges for each contiguous cutting segment.

| Parameter    | Type              | Description                             |
| ------------ | ----------------- | --------------------------------------- |
| _Returns_    | `list[list[int]]` | A list of index lists, one per segment. |
| _Complexity_ |                   | O(n) time, O(n) space                   |

### `set_air_assist()`

```python
set_air_assist(mode: state.AirAssistMode) -> None
```

Set the air assist mode for subsequent commands.

| Parameter    | Type                  | Description           |
| ------------ | --------------------- | --------------------- |
| `mode`       | `state.AirAssistMode` | Air assist mode.      |
| _Returns_    | `None`                |                       |
| _Complexity_ |                       | O(1) time, O(1) space |

### `set_coolant()`

```python
set_coolant(mode: state.CoolantMode) -> None
```

Set the coolant mode for subsequent commands.

| Parameter    | Type                | Description           |
| ------------ | ------------------- | --------------------- |
| `mode`       | `state.CoolantMode` | Coolant mode.         |
| _Returns_    | `None`              |                       |
| _Complexity_ |                     | O(1) time, O(1) space |

### `set_feed_rate()`

```python
set_feed_rate(feed_rate: float) -> None
```

Set the feed rate for subsequent commands.

| Parameter    | Type    | Description           |
| ------------ | ------- | --------------------- |
| `feed_rate`  | `float` | Feed rate in mm/min.  |
| _Returns_    | `None`  |                       |
| _Complexity_ |         | O(1) time, O(1) space |

### `set_frequency()`

```python
set_frequency(frequency: int) -> None
```

Set the laser pulse frequency.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| `frequency`  | `int`  | Frequency in Hz.      |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(1) time, O(1) space |

### `set_head()`

```python
set_head(head_uid: str) -> None
```

Switch to a specific head by UID.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| `head_uid`   | `str`  | The head identifier.  |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(1) time, O(1) space |

### `set_head_coolant()`

```python
set_head_coolant(mode: state.HeadCoolantMode) -> None
```

Set the head coolant mode for subsequent commands.

| Parameter    | Type                    | Description           |
| ------------ | ----------------------- | --------------------- |
| `mode`       | `state.HeadCoolantMode` | Head coolant mode.    |
| _Returns_    | `None`                  |                       |
| _Complexity_ |                         | O(1) time, O(1) space |

### `set_power()`

```python
set_power(power: float) -> None
```

Set the cutting power for subsequent commands.

| Parameter    | Type    | Description            |
| ------------ | ------- | ---------------------- |
| `power`      | `float` | Power level (0.0–1.0). |
| _Returns_    | `None`  |                        |
| _Complexity_ |         | O(1) time, O(1) space  |

### `set_power_mode()`

```python
set_power_mode(mode: state.PowerMode) -> None
```

Set the laser power mode for subsequent commands.

| Parameter    | Type              | Description           |
| ------------ | ----------------- | --------------------- |
| `mode`       | `state.PowerMode` | Power mode.           |
| _Returns_    | `None`            |                       |
| _Complexity_ |                   | O(1) time, O(1) space |

### `set_pulse_width()`

```python
set_pulse_width(pulse_width: float) -> None
```

Set the laser pulse width.

| Parameter     | Type    | Description                  |
| ------------- | ------- | ---------------------------- |
| `pulse_width` | `float` | Pulse width in microseconds. |
| _Returns_     | `None`  |                              |
| _Complexity_  |         | O(1) time, O(1) space        |

### `set_rapid_rate()`

```python
set_rapid_rate(rapid_rate: float) -> None
```

Set the rapid (traverse) rate for subsequent commands.

| Parameter    | Type    | Description           |
| ------------ | ------- | --------------------- |
| `rapid_rate` | `float` | Rapid rate in mm/min. |
| _Returns_    | `None`  |                       |
| _Complexity_ |         | O(1) time, O(1) space |

### `set_spindle_direction()`

```python
set_spindle_direction(direction: state.SpindleDirection) -> None
```

Set the spindle rotational direction for subsequent commands.

| Parameter    | Type                     | Description                        |
| ------------ | ------------------------ | ---------------------------------- |
| `direction`  | `state.SpindleDirection` | Spindle direction (`CW` or `CCW`). |
| _Returns_    | `None`                   |                                    |
| _Complexity_ |                          | O(1) time, O(1) space              |

### `set_spindle_rpm()`

```python
set_spindle_rpm(rpm: int) -> None
```

Set the spindle RPM for subsequent commands.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| `rpm`        | `int`  | Spindle RPM.          |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(1) time, O(1) space |

### `set_state_at()`

```python
set_state_at(idx: int, state: state.State) -> None
```

Overwrite the state at a specific command index.

| Parameter    | Type          | Description           |
| ------------ | ------------- | --------------------- |
| `idx`        | `int`         | The command index.    |
| `state`      | `state.State` | The new state.        |
| _Returns_    | `None`        |                       |
| _Complexity_ |               | O(1) time, O(1) space |

### `set_state_on_moving()`

```python
set_state_on_moving(state: state.State) -> None
```

Apply a state to all moving commands without an explicit state.

| Parameter    | Type          | Description           |
| ------------ | ------------- | --------------------- |
| `state`      | `state.State` | The state to apply.   |
| _Returns_    | `None`        |                       |
| _Complexity_ |               | O(n) time, O(1) space |

### `set_sync_pitch()`

```python
set_sync_pitch(pitch: float) -> None
```

Set the spindle-sync pitch (mm per revolution) for subsequent feed moves; `0.0` switches back to
ordinary feed-per-minute motion. While active, feed moves run at `pitch × rpm` mm/min (rigid
tapping).

| Parameter    | Type    | Description                      |
| ------------ | ------- | -------------------------------- |
| `pitch`      | `float` | Sync pitch in mm per revolution. |
| _Returns_    | `None`  |                                  |
| _Complexity_ |         | O(1) time, O(1) space            |

### `smooth()`

```python
smooth(amount: int, corner_angle_threshold: float) -> None
```

Smooth all line-only segments using a Gaussian filter.

Arcs are linearized first. Segments containing curves are transferred unchanged. The smoothing
operates in place.

| Parameter                | Type    | Description                                                                  |
| ------------------------ | ------- | ---------------------------------------------------------------------------- |
| `amount`                 | `int`   | Smoothing strength (0-100). 0 is a no-op.                                    |
| `corner_angle_threshold` | `float` | Corners with an internal angle (in degrees) smaller than this are preserved. |
| _Returns_                | `None`  |                                                                              |
| _Complexity_             |         | O(n * k) time, O(n) space where k is the kernel size                         |

![Gaussian smoothing applied to a square path](images/ops-transform-smooth-smooth.png)

*Gaussian smoothing applied to a square path*

### `spindle_direction()`

```python
spindle_direction(idx: int) -> state.SpindleDirection
```

Get the spindle direction from a SetSpindleDirection command.

**Raises:** `TypeError` — If the command is not a SetSpindleDirection.

| Parameter    | Type                     | Description            |
| ------------ | ------------------------ | ---------------------- |
| `idx`        | `int`                    | Command index.         |
| _Returns_    | `state.SpindleDirection` | The spindle direction. |
| _Complexity_ |                          | O(1) time, O(1) space  |

### `spindle_rpm()`

```python
spindle_rpm(idx: int) -> int
```

Get the spindle RPM from a SetSpindleRpm command.

**Raises:** `TypeError` — If the command is not a SetSpindleRpm.

| Parameter    | Type  | Description           |
| ------------ | ----- | --------------------- |
| `idx`        | `int` | Command index.        |
| _Returns_    | `int` | Spindle RPM.          |
| _Complexity_ |       | O(1) time, O(1) space |

### `split_at()`

```python
split_at(command_type: Any) -> list[Ops]
```

Split the sequence at paired markers of the given type.

Returns a list of `Ops` sequences. Each matched start/end marker pair yields one `Ops` containing
the markers and their content. Commands that fall outside any pair are returned as additional `Ops`
segments, so concatenating all returned sequences reproduces the original.

**Raises:** `ValueError` — If `command_type` is not a supported start marker.

| Parameter      | Type        | Description                                                                        |
| -------------- | ----------- | ---------------------------------------------------------------------------------- |
| `command_type` | `Any`       | `CommandType.LAYER_START`, `WORKPIECE_START`, `OPS_SECTION_START`, or `JOB_START`. |
| _Returns_      | `list[Ops]` | A list of `Ops` sequences.                                                         |
| _Complexity_   |             | O(n) time, O(n) space                                                              |

### `split_into_subpaths()`

```python
split_into_subpaths() -> list[Ops]
```

Split this Ops sequence into separate subpaths.

| Parameter    | Type        | Description                               |
| ------------ | ----------- | ----------------------------------------- |
| _Returns_    | `list[Ops]` | A list of Ops sequences, one per subpath. |
| _Complexity_ |             | O(n) time, O(n) space                     |

### `state()`

```python
state(idx: int) -> Optional[state.State]
```

Get the machine state stored on a command (if available).

| Parameter    | Type                    | Description                           |
| ------------ | ----------------------- | ------------------------------------- |
| `idx`        | `int`                   | Command index.                        |
| _Returns_    | `Optional[state.State]` | The **State** at that index, or None. |
| _Complexity_ |                         | O(1) time, O(1) space                 |

### `state_at()`

```python
state_at(idx: int) -> state.State
```

Return the accumulated state at a given command index.

**Raises:** `IndexError` — If the index is out of range.

| Parameter    | Type          | Description              |
| ------------ | ------------- | ------------------------ |
| `idx`        | `int`         | The command index.       |
| _Returns_    | `state.State` | The state at that point. |
| _Complexity_ |               | O(1) time, O(1) space    |

### `state_block_end()`

```python
state_block_end() -> None
```

Mark the end of a state block.

| Parameter    | Type   | Description           |
| ------------ | ------ | --------------------- |
| _Returns_    | `None` |                       |
| _Complexity_ |        | O(1) time, O(1) space |

### `state_block_start()`

```python
state_block_start(name: Optional[str]) -> None
```

Mark the start of a state block.

| Parameter    | Type            | Description           |
| ------------ | --------------- | --------------------- |
| `name`       | `Optional[str]` | Optional block name.  |
| _Returns_    | `None`          |                       |
| _Complexity_ |                 | O(1) time, O(1) space |

### `state_blocks()`

```python
state_blocks() -> list[types.StateBlock]
```

Return all state blocks across all sections.

**Raises:** `RuntimeError` — If state block nesting is invalid.

| Parameter    | Type                     | Description                 |
| ------------ | ------------------------ | --------------------------- |
| _Returns_    | `list[types.StateBlock]` | List of StateBlock objects. |
| _Complexity_ |                          | O(n) time, O(n) space       |

### `sub_ops()`

```python
sub_ops(indices: Sequence[int]) -> Ops
```

Extract a subset of commands by index.

| Parameter    | Type            | Description                                                |
| ------------ | --------------- | ---------------------------------------------------------- |
| `indices`    | `Sequence[int]` | List of command indices to extract.                        |
| _Returns_    | `Ops`           | A new Ops sequence containing only the specified commands. |
| _Complexity_ |                 | O(n) time, O(n) space                                      |

### `subpath_indices()`

```python
subpath_indices() -> list[list[int]]
```

Return index ranges for each subpath.

| Parameter    | Type              | Description                             |
| ------------ | ----------------- | --------------------------------------- |
| _Returns_    | `list[list[int]]` | A list of index lists, one per subpath. |
| _Complexity_ |                   | O(n) time, O(n) space                   |

### `subtract_regions()`

```python
subtract_regions(regions: Sequence[Sequence[tuple[float, float]]]) -> None
```

Subtract polygonal regions from the cutting paths.

| Parameter    | Type                                      | Description                                                         |
| ------------ | ----------------------------------------- | ------------------------------------------------------------------- |
| `regions`    | `Sequence[Sequence[tuple[float, float]]]` | List of polygons, each being a list of `(x, y)` vertices.           |
| _Returns_    | `None`                                    |                                                                     |
| _Complexity_ |                                           | O(n * m) time, O(n) space where m is the number of polygon vertices |

### `sync_pitch()`

```python
sync_pitch(idx: int) -> float
```

Get the sync pitch from a SetSyncPitch command.

**Raises:** `TypeError` — If the command is not a SetSyncPitch.

| Parameter    | Type    | Description                          |
| ------------ | ------- | ------------------------------------ |
| `idx`        | `int`   | Command index.                       |
| _Returns_    | `float` | The sync pitch in mm per revolution. |
| _Complexity_ |         | O(1) time, O(1) space                |

### `to_dict()`

```python
to_dict() -> dict
```

Serialize this Ops sequence to a dict suitable for JSON export.

| Parameter    | Type   | Description                   |
| ------------ | ------ | ----------------------------- |
| _Returns_    | `dict` | A Python dict representation. |
| _Complexity_ |        | O(n) time, O(n) space         |

### `to_geometry()`

```python
to_geometry() -> geo.Geometry
```

Convert this Ops sequence back into a Geometry.

| Parameter    | Type           | Description                             |
| ------------ | -------------- | --------------------------------------- |
| _Returns_    | `geo.Geometry` | A Geometry representing the same paths. |
| _Complexity_ |                | O(n) time, O(n) space                   |

### `to_numpy_arrays()`

```python
to_numpy_arrays() -> dict
```

Serialize this Ops sequence to numpy arrays.

| Parameter    | Type   | Description                    |
| ------------ | ------ | ------------------------------ |
| _Returns_    | `dict` | A Python dict of numpy arrays. |
| _Complexity_ |        | O(n) time, O(n) space          |

### `transfer_command_from()`

```python
transfer_command_from(source: Ops, idx: int) -> None
```

Transfer (move) a single command from another Ops sequence into this one.

| Parameter    | Type   | Description                       |
| ------------ | ------ | --------------------------------- |
| `source`     | `Ops`  | The source Ops sequence.          |
| `idx`        | `int`  | Index of the command to transfer. |
| _Returns_    | `None` |                                   |
| _Complexity_ |        | O(1) time, O(1) space             |

### `transform()`

```python
transform(matrix: geo.types.TransformMatrix) -> None
```

Apply a 4x4 affine transformation matrix to all geometry.

See `geo.types.TransformMatrix` for the matrix layout.

| Parameter    | Type                        | Description                         |
| ------------ | --------------------------- | ----------------------------------- |
| `matrix`     | `geo.types.TransformMatrix` | A 4x4 affine transformation matrix. |
| _Returns_    | `None`                      |                                     |
| _Complexity_ |                             | O(n) time, O(n) space               |

### `transform_layers()`

```python
transform_layers(callback: Any) -> None
```

Transform each layer by calling a Python callback with the layer UID and ops.

The callback receives `(layer_uid: str, layer_ops: Ops)` and should mutate the layer_ops in place.

| Parameter    | Type   | Description                                    |
| ------------ | ------ | ---------------------------------------------- |
| `callback`   | `Any`  | A callable accepting `(layer_uid, layer_ops)`. |
| _Returns_    | `None` |                                                |
| _Complexity_ |        | O(n) time, O(n) space                          |

### `transform_moving()`

```python
transform_moving(on_endpoint: Any, on_aux_point: Optional[Any] = None) -> None
```

Transform moving commands by calling Python callbacks on each endpoint and aux point.

The `on_endpoint` callback receives `(endpoint, extra_axes)` and should mutate the endpoint list
in-place. The optional `on_aux_point` callback receives control points for curve commands.

| Parameter      | Type                   | Description                                                    |
| -------------- | ---------------------- | -------------------------------------------------------------- |
| `on_endpoint`  | `Any`                  | Callable `(endpoint, extra_axes) -> None`.                     |
| `on_aux_point` | `Optional[Any] = None` | Optional callable `(point,) -> None` for curve control points. |
| _Returns_      | `None`                 |                                                                |
| _Complexity_   |                        | O(n) time, O(1) space                                          |

### `translate()`

```python
translate(dx: float, dy: float, dz: float = 0.0) -> None
```

Translate all moving commands by the given offset.

| Parameter    | Type          | Description             |
| ------------ | ------------- | ----------------------- |
| `dx`         | `float`       | X offset.               |
| `dy`         | `float`       | Y offset.               |
| `dz`         | `float = 0.0` | Z offset (default 0.0). |
| _Returns_    | `None`        |                         |
| _Complexity_ |               | O(n) time, O(1) space   |

### `translate_layers()`

```python
translate_layers(
    default_offset: tuple[float, float, float],
    layer_offsets: Optional[dict] = None,
) -> None
```

Translate each layer by its own offset, with a default fallback.

| Parameter        | Type                         | Description                                                    |
| ---------------- | ---------------------------- | -------------------------------------------------------------- |
| `default_offset` | `tuple[float, float, float]` | The `(x, y, z)` offset for layers not listed in layer_offsets. |
| `layer_offsets`  | `Optional[dict] = None`      | Optional dict mapping layer UIDs to `(x, y, z)` offsets.       |
| _Returns_        | `None`                       |                                                                |
| _Complexity_     |                              | O(n) time, O(1) space                                          |

### `without_state()`

```python
without_state() -> Ops
```

Return a copy with all state commands removed.

| Parameter    | Type  | Description                                |
| ------------ | ----- | ------------------------------------------ |
| _Returns_    | `Ops` | A new Ops containing only moving commands. |
| _Complexity_ |       | O(n) time, O(n) space                      |

### `workpiece_end()`

```python
workpiece_end(workpiece_uid: str) -> None
```

Mark the end of a workpiece.

| Parameter       | Type   | Description               |
| --------------- | ------ | ------------------------- |
| `workpiece_uid` | `str`  | The workpiece identifier. |
| _Returns_       | `None` |                           |
| _Complexity_    |        | O(1) time, O(1) space     |

### `workpiece_start()`

```python
workpiece_start(workpiece_uid: str) -> None
```

Mark the start of a workpiece.

| Parameter       | Type   | Description               |
| --------------- | ------ | ------------------------- |
| `workpiece_uid` | `str`  | The workpiece identifier. |
| _Returns_       | `None` |                           |
| _Complexity_    |        | O(1) time, O(1) space     |

### `workpiece_uid()`

```python
workpiece_uid(idx: int) -> str
```

Get the workpiece UID from a WorkpieceStart or WorkpieceEnd command.

**Raises:** `TypeError` — If the command is not a Workpiece command.

| Parameter    | Type  | Description               |
| ------------ | ----- | ------------------------- |
| `idx`        | `int` | Command index.            |
| _Returns_    | `str` | The workpiece identifier. |
| _Complexity_ |       | O(1) time, O(1) space     |

## OpsSection

A section of operations parsed into marker and content index groups.

Produced by **Ops.sections** when splitting an Ops sequence into logical sections based on
`OpsSectionStart`/`OpsSectionEnd` markers.

### `content_indices`

```python
content_indices: list[int]
```

Indices of the content commands belonging to this section.

### `marker_indices`

```python
marker_indices: list[int]
```

Indices of the section-marker commands (start/end) for this section.

### `raster_mode`

```python
raster_mode: Optional[types.RasterMode]
```

The raster mode of this section, if any.

### `section_type`

```python
section_type: Optional[types.SectionType]
```

The type of this section (VectorOutline or RasterFill), if any.

### `content()`

```python
content(ops: Ops) -> Ops
```

Extract the content commands of this section from an Ops sequence.

| Parameter    | Type  | Description                                            |
| ------------ | ----- | ------------------------------------------------------ |
| `ops`        | `Ops` | The Ops sequence containing this section.              |
| _Returns_    | `Ops` | A new Ops containing only the content of this section. |
| _Complexity_ |       | O(n) time, O(n) space                                  |

### `state_block_content()`

```python
state_block_content(ops: Ops, block: types.StateBlock) -> Ops
```

Extract a specific state block's content as Ops.

| Parameter    | Type               | Description                                    |
| ------------ | ------------------ | ---------------------------------------------- |
| `ops`        | `Ops`              | The parent Ops sequence.                       |
| `block`      | `types.StateBlock` | The StateBlock to extract.                     |
| _Returns_    | `Ops`              | A new Ops containing only the block's content. |
| _Complexity_ |                    | O(n) time, O(n) space                          |

### `state_blocks()`

```python
state_blocks(ops: Ops) -> list[types.StateBlock]
```

Return the state blocks within this section.

**Raises:** `RuntimeError` — If state block nesting is invalid.

| Parameter    | Type                     | Description                 |
| ------------ | ------------------------ | --------------------------- |
| `ops`        | `Ops`                    | The parent Ops sequence.    |
| _Returns_    | `list[types.StateBlock]` | List of StateBlock objects. |
| _Complexity_ |                          | O(n) time, O(n) space       |

### `state_blocks_by_name()`

```python
state_blocks_by_name(ops: Ops, pattern: str) -> list[types.StateBlock]
```

Find state blocks by name pattern (`*` prefix match or exact).

**Raises:** `RuntimeError` — If state block nesting is invalid.

| Parameter    | Type                     | Description                                                 |
| ------------ | ------------------------ | ----------------------------------------------------------- |
| `ops`        | `Ops`                    | The parent Ops sequence.                                    |
| `pattern`    | `str`                    | Name pattern (`"cell-*"` for prefix, `"labels"` for exact). |
| _Returns_    | `list[types.StateBlock]` | List of matching StateBlock objects.                        |
| _Complexity_ |                          | O(n) time, O(n) space                                       |

## OpsSectionRange

A contiguous range of indices that belong to a section.

Similar to **OpsSection** but stores start/end index ranges instead of individual index lists.
Produced by **Ops.section_ranges**.

### `content_indices`

```python
content_indices: list[int]
```

Starting index of the content within this section range.

### `marker_indices`

```python
marker_indices: list[int]
```

Indices of the section-marker commands that bracket this range.

### `raster_mode`

```python
raster_mode: Optional[types.RasterMode]
```

The raster mode of this section range, if any.

### `section_type`

```python
section_type: Optional[types.SectionType]
```

The type of this section range (VectorOutline or RasterFill), if any.

### `content()`

```python
content(ops: Ops) -> Ops
```

Extract the content commands of this section range from an Ops sequence.

Extract the content commands of this section range from an Ops sequence.

| Parameter    | Type  | Description                                                  |
| ------------ | ----- | ------------------------------------------------------------ |
| `ops`        | `Ops` | The Ops sequence containing this section.                    |
| _Returns_    | `Ops` | A new Ops containing only the content of this section range. |
| _Complexity_ |       | O(n) time, O(n) space                                        |

## VertexGroup

One rendering group (flat or rotary) with all vertex & overlay buffers.

Vertex and attribute arrays are stored as **CompressedArray** to reduce memory footprint between
compilation and GPU upload. Command offsets remain plain numpy arrays because they are small and
accessed frequently during playback.

### `is_rotary`

```python
is_rotary: bool
```

### `overlay_attrib`

```python
overlay_attrib: compressed_array.CompressedArray
```

### `overlay_cmd_offsets`

```python
overlay_cmd_offsets: numpy.NDArray[numpy.int32]
```

### `overlay_positions`

```python
overlay_positions: compressed_array.CompressedArray
```

### `powered_attrib`

```python
powered_attrib: compressed_array.CompressedArray
```

### `powered_cmd_offsets`

```python
powered_cmd_offsets: numpy.NDArray[numpy.int32]
```

### `powered_verts`

```python
powered_verts: compressed_array.CompressedArray
```

### `travel_cmd_offsets`

```python
travel_cmd_offsets: numpy.NDArray[numpy.int32]
```

### `travel_verts`

```python
travel_verts: compressed_array.CompressedArray
```

### `zero_power_verts`

```python
zero_power_verts: compressed_array.CompressedArray
```
