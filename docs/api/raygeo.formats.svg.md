---
title: raygeo.formats.svg
sidebar_label: raygeo.formats.svg
---

![SVG path data parsed into geometries](images/formats-svg-parsing.png)

*SVG path data parsed into geometries* SVG parsing and geometry extraction.

Extracts Geometry objects from SVG documents — as a flat list, grouped by layer or by color, or as a
tree of the document's groups — and provides parsers for path data and transforms, length handling,
metadata extraction and path export.

## GroupKey

How the layer key of a shape is chosen in a group tree.

The key is the bucket a shape's geometry is collected under, so that a caller can turn each key into
a layer.

**Values:**

- `COLOR` — The shape's color, chosen with the `color_attr` argument.
- `TOP_LEVEL_GROUP` — The `id` of the top-level `<g>` the shape sits in, when it has one; an empty
  key for a shape outside every one.

## SvgGroup

One `<g>` element of an SVG document.

### `buckets`

```python
buckets: list[tuple[str, geo.Geometry]]
```

The shapes directly inside the group, outside every child group, as `(layer_key, geometry)` pairs in
key order. A key appears only when it has geometry.

### `children`

```python
children: list[SvgGroup]
```

The groups directly inside it, in document order.

### `id`

```python
id: str
```

The `id` attribute, or an empty string for a group without one.

### `label`

```python
label: str
```

The group's Inkscape label, else its `id`.

### `path`

```python
path: list[int]
```

Where the group sits, one index per `<g>` above it. Pass it to `filter_svg_group` to render this
group on its own.

## Functions

### `filter_svg_by_color()`

```python
filter_svg_by_color(
    svg_str: str,
    color_key: str,
    color_attr: formats.svg.color.ColorAttr = raygeo.formats.svg.color.ColorAttr.ANY,
) -> str
```

Return a copy of the SVG containing only shapes of one color.

Non-matching shapes are removed, preserving the rest of the document (groups, defs, namespaces)
verbatim. Useful for rendering a color layer's base image.

| Parameter    | Type                                                                   | Description                                                |
| ------------ | ---------------------------------------------------------------------- | ---------------------------------------------------------- |
| `svg_str`    | `str`                                                                  | SVG document as a string.                                  |
| `color_key`  | `str`                                                                  | Color bucket key to keep (e.g. '#ff0000' or '\_no_color'). |
| `color_attr` | `formats.svg.color.ColorAttr = raygeo.formats.svg.color.ColorAttr.ANY` | Color attribute to bucket by.                              |
| _Returns_    | `str`                                                                  | The filtered SVG document as a string.                     |
| _Complexity_ |                                                                        | O(n) where n = size of SVG document                        |

### `filter_svg_group()`

```python
filter_svg_group(svg_str: str, path: list[int]) -> str
```

Return a copy of the SVG containing only what one group draws.

The group is addressed by the path the group tree reports it under: one step per `<g>` on the way
down, each the index of the group among the groups directly inside its parent. The empty path is the
whole document. This is the order `svg_string_to_group_tree` walks, so a caller can number the
groups it reads and filter by those numbers.

Everything the group draws is kept, and nothing else: the shapes of the groups it sits in are
removed, while its transforms still place it where it belongs. Content outside every `<g>` belongs
to the document rather than to the group, so it is removed too.

Useful for rendering one group's part of a page without the parts of its neighbours.

The empty path is the whole document and is returned unchanged.

**Raises:** `ValueError` — When the SVG cannot be parsed, or has no

```
group at `path`.
```

| Parameter    | Type        | Description                                           |
| ------------ | ----------- | ----------------------------------------------------- |
| `svg_str`    | `str`       | SVG document as a string.                             |
| `path`       | `list[int]` | Position of the group, one index per enclosing level. |
| _Returns_    | `str`       | The filtered SVG document as a string.                |
| _Complexity_ |             | O(n) where n = size of SVG document                   |

### `geometry_to_svg_path()`

```python
geometry_to_svg_path(geometry: geo.Geometry, width: int, height: int) -> str
```

Convert a normalized Geometry to an SVG path d attribute string.

The geometry coordinates should be in normalized [0, 1] space. Coordinates are scaled to pixel
dimensions via width and height, with the Y axis flipped (SVG Y increases downward).

| Parameter    | Type           | Description                                    |
| ------------ | -------------- | ---------------------------------------------- |
| `geometry`   | `geo.Geometry` | A Geometry object with normalized coordinates. |
| `width`      | `int`          | Target pixel width.                            |
| `height`     | `int`          | Target pixel height.                           |
| _Returns_    | `str`          | SVG path d attribute string.                   |
| _Complexity_ |                | O(n) where n = number of commands              |

### `parse_svg_path_data()`

```python
parse_svg_path_data(
    path_data: str,
    transform: numpy.NDArray[numpy.float64] | None = None,
    scale_x: float = 1,
    scale_y: float = 1,
) -> list[geo.Geometry]
```

Parse an SVG path d attribute into a list of Geometry objects.

Supports M/m, L/l, H/h, V/v, C/c, Z/z commands. Cubic Bezier curves are flattened to line segments
(20 steps).

| Parameter    | Type                                              | Description                                             |
| ------------ | ------------------------------------------------- | ------------------------------------------------------- |
| `path_data`  | `str`                                             | SVG path d attribute string.                            |
| `transform`  | `numpy.NDArray[numpy.float64] &#124; None = None` | 3x3 affine transformation matrix, or None for identity. |
| `scale_x`    | `float = 1`                                       | X-axis scale factor for coordinate transform.           |
| `scale_y`    | `float = 1`                                       | Y-axis scale factor for coordinate transform.           |
| _Returns_    | `list[geo.Geometry]`                              | List of Geometry objects, one per subpath.              |
| _Complexity_ |                                                   | O(n) where n = length of path data                      |

### `svg_string_to_geometries()`

```python
svg_string_to_geometries(
    svg_str: str,
    scale_x: float = 1,
    scale_y: float = 1,
) -> list[geo.Geometry]
```

Parse an SVG string and extract all path elements as Geometry objects.

Recursively traverses the SVG XML tree, extracting d attributes from path elements and converting
them to Geometry.

| Parameter    | Type                 | Description                                      |
| ------------ | -------------------- | ------------------------------------------------ |
| `svg_str`    | `str`                | SVG document as a string.                        |
| `scale_x`    | `float = 1`          | X-axis scale factor for coordinate transform.    |
| `scale_y`    | `float = 1`          | Y-axis scale factor for coordinate transform.    |
| _Returns_    | `list[geo.Geometry]` | List of Geometry objects from all path elements. |
| _Complexity_ |                      | O(n) where n = size of SVG document              |

### `svg_string_to_geometries_by_color()`

```python
svg_string_to_geometries_by_color(
    svg_str: str,
    scale_x: float = 1,
    scale_y: float = 1,
    color_attr: formats.svg.color.ColorAttr = raygeo.formats.svg.color.ColorAttr.FILL,
) -> list[tuple[str, list[geo.Geometry]]]
```

Extract geometries grouped by color.

Walks the entire SVG tree and buckets shapes by their resolved fill/stroke color, applying SVG
inheritance for presentation attributes. Bucket keys are lowercase #rrggbb hex strings; shapes with
no usable color go into a '\_no_color' bucket.

| Parameter    | Type                                                                    | Description                                   |
| ------------ | ----------------------------------------------------------------------- | --------------------------------------------- |
| `svg_str`    | `str`                                                                   | SVG document as a string.                     |
| `scale_x`    | `float = 1`                                                             | X-axis scale factor for coordinate transform. |
| `scale_y`    | `float = 1`                                                             | Y-axis scale factor for coordinate transform. |
| `color_attr` | `formats.svg.color.ColorAttr = raygeo.formats.svg.color.ColorAttr.FILL` | Color attribute to bucket by.                 |
| _Returns_    | `list[tuple[str, list[geo.Geometry]]]`                                  | List of (color_key, geometry_list) tuples.    |
| _Complexity_ |                                                                         | O(n) where n = size of SVG document           |

### `svg_string_to_geometries_by_layer()`

```python
svg_string_to_geometries_by_layer(
    svg_str: str,
    scale_x: float = 1,
    scale_y: float = 1,
) -> list[tuple[str, list[geo.Geometry]]]
```

Extract geometries grouped by top-level <g> layer.

Returns a list of (layer_id, geometries) tuples. Only top-level <g> elements with an id attribute
are treated as layers.

| Parameter    | Type                                   | Description                                   |
| ------------ | -------------------------------------- | --------------------------------------------- |
| `svg_str`    | `str`                                  | SVG document as a string.                     |
| `scale_x`    | `float = 1`                            | X-axis scale factor for coordinate transform. |
| `scale_y`    | `float = 1`                            | Y-axis scale factor for coordinate transform. |
| _Returns_    | `list[tuple[str, list[geo.Geometry]]]` | List of (layer_id, geometry_list) tuples.     |
| _Complexity_ |                                        | O(n) where n = size of SVG document           |

### `svg_string_to_geometry()`

```python
svg_string_to_geometry(
    svg_str: str,
    scale_x: float = 1,
    scale_y: float = 1,
) -> geo.Geometry
```

Parse an SVG string and merge all subpaths into a single Geometry.

Like svg_string_to_geometries but returns one combined Geometry instead of a list, avoiding a
Python-side merge loop.

| Parameter    | Type           | Description                                   |
| ------------ | -------------- | --------------------------------------------- |
| `svg_str`    | `str`          | SVG document as a string.                     |
| `scale_x`    | `float = 1`    | X-axis scale factor for coordinate transform. |
| `scale_y`    | `float = 1`    | Y-axis scale factor for coordinate transform. |
| _Returns_    | `geo.Geometry` | A single Geometry containing all paths.       |
| _Complexity_ |                | O(n) where n = size of SVG document           |

### `svg_string_to_geometry_by_color()`

```python
svg_string_to_geometry_by_color(
    svg_str: str,
    scale_x: float = 1,
    scale_y: float = 1,
    color_attr: formats.svg.color.ColorAttr = raygeo.formats.svg.color.ColorAttr.FILL,
) -> list[tuple[str, geo.Geometry]]
```

Extract geometries grouped by color, merged into one Geometry each.

Like svg_string_to_geometries_by_color but merges each color bucket's subpaths into a single
Geometry, avoiding a Python merge loop.

| Parameter    | Type                                                                    | Description                                   |
| ------------ | ----------------------------------------------------------------------- | --------------------------------------------- |
| `svg_str`    | `str`                                                                   | SVG document as a string.                     |
| `scale_x`    | `float = 1`                                                             | X-axis scale factor for coordinate transform. |
| `scale_y`    | `float = 1`                                                             | Y-axis scale factor for coordinate transform. |
| `color_attr` | `formats.svg.color.ColorAttr = raygeo.formats.svg.color.ColorAttr.FILL` | Color attribute to bucket by.                 |
| _Returns_    | `list[tuple[str, geo.Geometry]]`                                        | List of (color_key, merged_geometry) tuples.  |
| _Complexity_ |                                                                         | O(n) where n = size of SVG document           |

### `svg_string_to_geometry_by_layer()`

```python
svg_string_to_geometry_by_layer(
    svg_str: str,
    scale_x: float = 1,
    scale_y: float = 1,
) -> list[tuple[str, geo.Geometry]]
```

Extract geometries grouped by layer, merged into one Geometry each.

Like svg_string_to_geometries_by_layer but merges each layer's subpaths into a single Geometry,
avoiding a Python merge loop.

| Parameter    | Type                             | Description                                   |
| ------------ | -------------------------------- | --------------------------------------------- |
| `svg_str`    | `str`                            | SVG document as a string.                     |
| `scale_x`    | `float = 1`                      | X-axis scale factor for coordinate transform. |
| `scale_y`    | `float = 1`                      | Y-axis scale factor for coordinate transform. |
| _Returns_    | `list[tuple[str, geo.Geometry]]` | List of (layer_id, merged_geometry) tuples.   |
| _Complexity_ |                                  | O(n) where n = size of SVG document           |

### `svg_string_to_group_tree()`

```python
svg_string_to_group_tree(
    svg_str: str,
    scale_x: float = 1,
    scale_y: float = 1,
    key: formats.svg.GroupKey = raygeo.formats.svg.GroupKey.TOP_LEVEL_GROUP,
    color_attr: formats.svg.color.ColorAttr = raygeo.formats.svg.color.ColorAttr.FILL,
) -> tuple[list[tuple[str, geo.Geometry]], list[formats.svg.SvgGroup]]
```

Parse an SVG string, keeping the group structure of the document.

Every `<g>` becomes one SvgGroup holding the shapes that sit directly inside it, outside every child
group. Returns the shapes outside every `<g>` and the groups directly inside the root.

Each shape is collected under a layer key, chosen with `key`: the `id` of the top-level group it
sits in (an empty key outside every one), or its color. A key appears only when it has geometry.

A group without shapes and without groups of its own is left out. The shapes a `<use>` element
references belong to the group holding the `<use>`.

Each group reports its `path`, one index per `<g>` above it. `filter_svg_group` takes that path, so
a caller can render any group the tree reports on its own.

| Parameter    | Type                                                                    | Description                                            |
| ------------ | ----------------------------------------------------------------------- | ------------------------------------------------------ |
| `svg_str`    | `str`                                                                   | SVG document as a string.                              |
| `scale_x`    | `float = 1`                                                             | X-axis scale factor for coordinate transform.          |
| `scale_y`    | `float = 1`                                                             | Y-axis scale factor for coordinate transform.          |
| `key`        | `formats.svg.GroupKey = raygeo.formats.svg.GroupKey.TOP_LEVEL_GROUP`    | Chooses the layer key of each shape.                   |
| `color_attr` | `formats.svg.color.ColorAttr = raygeo.formats.svg.color.ColorAttr.FILL` | The color to bucket by when `key` is `GroupKey.COLOR`. |
| _Returns_    | `tuple[list[tuple[str, geo.Geometry]], list[formats.svg.SvgGroup]]`     | The shapes outside every group and the root's groups.  |
| _Complexity_ |                                                                         | O(n) where n = size of SVG document                    |

![Layers that hold groups: each keeps the shapes inside it](images/formats-svg-group-tree.png)

*Layers that hold groups: each keeps the shapes inside it*
