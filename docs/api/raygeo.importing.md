---
title: raygeo.importing
sidebar_label: raygeo.importing
---

Format-independent import pipeline.

The format readers answer what a file draws. This module turns that answer into the facts an
application needs to place the content in a document: the source page size and coordinate system,
the layers, and one layout item per resulting workpiece. The result contains plain geometry,
rectangles and affine matrices; the embedding application creates its own document objects from
them.

Warnings and errors are notices with a stable code, so the embedding application can translate them.

## ImportManifest

The result of the scan phase.

### `errors`

```python
errors: list[ImportNotice]
```

Problems that may prevent a complete import.

### `has_z_variation`

```python
has_z_variation: bool
```

Whether the file's geometry spans several Z levels.

### `is_unitless`

```python
is_unitless: bool
```

Whether the file does not state a unit.

### `layers`

```python
layers: list[LayerInfo]
```

Layers the file contains.

### `natural_size_mm`

```python
natural_size_mm: Optional[tuple[float, float]]
```

Document size in millimetres, if the format defines one.

### `title`

```python
title: Optional[str]
```

Document title.

### `warnings`

```python
warnings: list[ImportNotice]
```

Non-critical issues found while scanning.

## ImportMode

How a source is turned into vectors.

**Values:**

- `PASSTHROUGH` — Use the geometry stored in the file.
- `TRACE` — Trace a raster representation of the file.

## ImportNode

One node of a vectorized document's tree.

A shape is a leaf; a group holds the nodes inside it. The nesting is the file's own, so nothing
downstream rebuilds it from ids.

### `children`

```python
children: list[ImportNode]
```

The nodes inside this one, for a group.

### `geometry`

```python
geometry: Optional[geo.Geometry]
```

The shape's geometry in native coordinates, for a shape.

### `name`

```python
name: Optional[str]
```

Display name, for a group.

### `node_id`

```python
node_id: str
```

The node's identifier in the file.

## ImportNotice

A warning or error raised while importing.

### `code`

```python
code: ImportNoticeCode
```

What the notice is about, for applications that translate it themselves.

### `detail`

```python
detail: Optional[str]
```

What the notice refers to, if anything.

### `message`

```python
message: str
```

The notice as an English sentence.

## ImportNoticeCode

What a warning or error is about.

An embedding application translates a notice by matching on this value, so the set of possible
notices is part of the API rather than something a caller has to discover by reading strings.

**Values:**

- `CONTENT_DAMAGED` — Unreadable tokens were skipped in the page content.
- `DOTTED_LINES` — Dotted lines are not returned.
- `ENCRYPTED` — The file is encrypted and cannot be read.
- `FONT_NOT_EMBEDDED` — A font is not embedded; a system font was used.
- `FONT_UNSUPPORTED` — A font program could not be read.
- `FORM_RECURSION` — A form XObject invokes itself and was skipped.
- `GLYPH_MISSING` — Glyphs of an embedded font could not be found.
- `GRAPHICS_STATE_DEPTH` — The graphics state is nested too deeply.
- `IMPORT_FAILED` — The file could not be read for a reason without a code of its own.
- `INLINE_IMAGES` — Images are not returned.
- `MODE_UNSUPPORTED` — The requested mode is not implemented by the reader.
- `NO_PAGES` — The file contains no pages.
- `NO_VECTOR_GEOMETRY` — The file contains no vector geometry.
- `PAGE_BOX_DEFAULTED` — The page has no usable MediaBox.
- `PAGE_TOO_COMPLEX` — The page is too complex; part of it was not read.
- `TEXT_UNSUPPORTED` — Text could not be read at all.

## ImportResult

The complete result of an import.

### `errors`

```python
errors: list[ImportNotice]
```

Problems that prevented a complete import.

### `layout`

```python
layout: list[LayoutItem]
```

One entry per workpiece to create.

### `manifest`

```python
manifest: ImportManifest
```

File metadata and layer discovery.

### `parsed`

```python
parsed: Optional[ParsedDocument]
```

Geometric facts, or `None` when parsing failed.

### `vectorized`

```python
vectorized: Optional[VectorizedDocument]
```

Vectorized geometry, or `None` when vectorization failed.

### `warnings`

```python
warnings: list[ImportNotice]
```

Non-critical issues.

## ImportSpec

Options controlling how a file is imported.

### `active_layer_ids`

```python
active_layer_ids: Optional[list[str]]
```

Restrict the import to these source layer ids.

### `group_imported_layers`

```python
group_imported_layers: bool
```

Wrap the imported items in one group.

### `layer_import_mode`

```python
layer_import_mode: LayerImportMode
```

How source layers are mapped into the document.

### `mode`

```python
mode: ImportMode
```

Whether to use stored vectors or trace a raster.

### `ppi`

```python
ppi: float
```

Pixels per inch used for raster-derived sources.

### `trace_auto_threshold`

```python
trace_auto_threshold: bool
```

Derive the trace threshold from the image's histogram.

### `trace_invert`

```python
trace_invert: bool
```

Trace light content instead of dark content.

### `trace_threshold`

```python
trace_threshold: float
```

Trace threshold in the 0..1 range.

## LayerGeometry

The geometry of one layer, in native coordinates.

### `color`

```python
color: Optional[str]
```

Display colour as a hex string, if known.

### `content_bounds`

```python
content_bounds: tuple[float, float, float, float]
```

Bounding rectangle as `(x, y, width, height)`.

### `layer_id`

```python
layer_id: str
```

The layer's identifier.

### `name`

```python
name: str
```

The layer's display name.

## LayerImportMode

How source layers map to the embedding application's documents.

**Values:**

- `FLATTEN` — Merge everything into one item.
- `MAP_TO_EXISTING` — Merge source layers into the existing content.
- `NEW_WORKFLOWS` — Give each source layer its own document layer.

## LayerInfo

A layer discovered during the scan phase.

### `color`

```python
color: Optional[tuple[float, float, float]]
```

Display colour in the 0..1 range, if the file states one.

### `default_active`

```python
default_active: bool
```

Whether the layer is visible by default.

### `feature_count`

```python
feature_count: Optional[int]
```

Number of geometric features on the layer, if known.

### `id`

```python
id: str
```

The layer's identifier within the file.

### `name`

```python
name: str
```

The layer's display name.

## LayoutItem

One item to turn into a workpiece, or into a group of them.

### `as_group`

```python
as_group: bool
```

Whether this item stands for a group of one merged part.

### `children`

```python
children: list[LayoutItem]
```

The items inside this one, when it stands for a group.

### `color`

```python
color: Optional[str]
```

Display colour as a hex string, if known.

### `crop_window`

```python
crop_window: tuple[float, float, float, float]
```

The part of the source the item uses, in native coordinates.

### `geometry`

```python
geometry: Optional[geo.Geometry]
```

Explicit geometry for the item, or `None` to use the layer's.

### `layer_ids`

```python
layer_ids: list[str]
```

The layers covering this item, in layer order.

### `node_id`

```python
node_id: Optional[str]
```

The node of the tree this item stands for, if any.

### `node_name`

```python
node_name: Optional[str]
```

The node's display name, when it has one.

### `normalization_matrix`

```python
normalization_matrix: geo.Matrix
```

Transform from native coordinates to normalized (0..1, Y-up).

### `world_matrix`

```python
world_matrix: geo.Matrix
```

Transform from normalized (0..1, Y-up) to world millimetres.

## ParsedDocument

The result of the parse phase.

### `background_world_transform`

```python
background_world_transform: geo.Matrix
```

Transform placing a background image in the world frame.

### `document_bounds`

```python
document_bounds: tuple[float, float, float, float]
```

The document's bounds as `(x, y, width, height)`.

### `geometry_is_relative_to_bounds`

```python
geometry_is_relative_to_bounds: bool
```

Whether geometry is relative to its content bounds.

### `is_cropped_to_content`

```python
is_cropped_to_content: bool
```

Whether the bounds are already cropped to the content.

### `is_y_down`

```python
is_y_down: bool
```

Whether the native Y axis points down.

### `layers`

```python
layers: list[LayerGeometry]
```

One entry per layer.

### `native_unit_to_mm`

```python
native_unit_to_mm: float
```

Multiplier converting native units to millimetres.

### `untrimmed_document_bounds`

```python
untrimmed_document_bounds: Optional[tuple[float, float, float, float]]
```

Bounds of the original page before trimming, if any.

### `world_frame_of_reference`

```python
world_frame_of_reference: tuple[float, float, float, float]
```

The document's frame in world coordinates.

## VectorizedDocument

The result of the vectorize phase.

### `geometries_by_layer`

```python
geometries_by_layer: list[tuple[str, geo.Geometry]]
```

One geometry per layer, keyed by layer id.

### `layer_node_ids`

```python
layer_node_ids: list[tuple[str, list[str]]]
```

The nodes each layer covers, keyed by layer id.

### `nodes`

```python
nodes: list[ImportNode]
```

The file's structure as a tree, empty when it has none.

## Functions

### `import_pdf()`

```python
import_pdf(
    data: bytes,
    spec: importing.ImportSpec | None = None,
) -> importing.ImportResult
```

Import a PDF through the generic pipeline.

Only the passthrough mode is implemented. The result always carries the scan manifest, even when
parsing fails. PDF trace vectorization belongs to the raster pipeline and is not part of the format
reader.

| Parameter    | Type                                      | Description                                                   |
| ------------ | ----------------------------------------- | ------------------------------------------------------------- |
| `data`       | `bytes`                                   | The PDF file's bytes.                                         |
| `spec`       | `importing.ImportSpec &#124; None = None` | Import options. Defaults to passthrough with no layer filter. |
| _Returns_    | `importing.ImportResult`                  | Manifest, parsed facts, vectorized geometry and layout items. |
| _Complexity_ |                                           | O(n) where n = size of the page's content streams             |
