---
title: raygeo.geo.shape.text
sidebar_label: raygeo.geo.shape.text
---

## FontConfig

### `bold`

```python
bold: bool
```

### `extra`

```python
extra: dict
```

### `family`

```python
family: str
```

### `font_family`

```python
font_family: str
```

### `font_size`

```python
font_size: float
```

### `italic`

```python
italic: bool
```

### `size`

```python
size: float
```

### `copy()`

```python
copy() -> FontConfig
```

| Parameter | Type         | Description |
| --------- | ------------ | ----------- |
| _Returns_ | `FontConfig` |             |

### `from_dict()`

```python
from_dict(data: Optional[dict]) -> FontConfig
```

| Parameter | Type             | Description |
| --------- | ---------------- | ----------- |
| `data`    | `Optional[dict]` |             |
| _Returns_ | `FontConfig`     |             |

### `get_font_metrics()`

```python
get_font_metrics() -> tuple[float, float, float]
```

| Parameter | Type                         | Description |
| --------- | ---------------------------- | ----------- |
| _Returns_ | `tuple[float, float, float]` |             |

![Ascent, descent, and height above the baseline](images/geo-shape-text-get-font-metrics.png)

*Ascent, descent, and height above the baseline*

### `get_text_position()`

```python
get_text_position(text: str, index: int) -> float
```

| Parameter | Type    | Description |
| --------- | ------- | ----------- |
| `text`    | `str`   |             |
| `index`   | `int`   |             |
| _Returns_ | `float` |             |

### `get_text_width()`

```python
get_text_width(text: str) -> float
```

| Parameter | Type    | Description |
| --------- | ------- | ----------- |
| `text`    | `str`   |             |
| _Returns_ | `float` |             |

![Text advance width and cursor position markers](images/geo-shape-text-get-text-width.png)

*Text advance width and cursor position markers*

### `to_dict()`

```python
to_dict() -> dict
```

| Parameter | Type   | Description |
| --------- | ------ | ----------- |
| _Returns_ | `dict` |             |

## Functions

### `get_glyph_advance()`

```python
get_glyph_advance(
    font_data: bytes,
    face_index: int,
    glyph_id: int,
) -> float | None
```

Return a glyph's advance width as a fraction of the em square.

| Parameter    | Type                | Description                                                |
| ------------ | ------------------- | ---------------------------------------------------------- |
| `font_data`  | `bytes`             | A TrueType/OpenType font program.                          |
| `face_index` | `int`               | The face index within the program.                         |
| `glyph_id`   | `int`               | The glyph to measure.                                      |
| _Returns_    | `float &#124; None` | The advance width, or `None` when the font cannot be read. |

### `get_glyph_for_char()`

```python
get_glyph_for_char(
    font_data: bytes,
    face_index: int,
    character: str,
) -> int | None
```

Map a Unicode character to a glyph id through a font's cmap.

| Parameter    | Type              | Description                                                    |
| ------------ | ----------------- | -------------------------------------------------------------- |
| `font_data`  | `bytes`           | A TrueType/OpenType font program.                              |
| `face_index` | `int`             | The face index within the program.                             |
| `character`  | `str`             | The character to look up.                                      |
| _Returns_    | `int &#124; None` | The glyph id, or `None` when the character is not in the font. |

### `get_glyph_for_code()`

```python
get_glyph_for_code(font_data: bytes, face_index: int, code: int) -> int | None
```

Map a character code to a glyph id through a font's symbol cmap.

This is the lookup for symbolic fonts, whose codes are not characters.

| Parameter    | Type              | Description                                               |
| ------------ | ----------------- | --------------------------------------------------------- |
| `font_data`  | `bytes`           | A TrueType/OpenType font program.                         |
| `face_index` | `int`             | The face index within the program.                        |
| `code`       | `int`             | The character code to look up.                            |
| _Returns_    | `int &#124; None` | The glyph id, or `None` when the code is not in the font. |

### `get_glyph_outline()`

```python
get_glyph_outline(
    font_data: bytes,
    face_index: int,
    glyph_id: int,
    size_pt: float,
) -> geo.Geometry | None
```

Return the glyph outline of one font glyph, in points.

The outline is placed with the baseline origin at `(0, 0)` and Y pointing up, but it is not
converted to millimetres.

| Parameter    | Type                       | Description                                     |
| ------------ | -------------------------- | ----------------------------------------------- |
| `font_data`  | `bytes`                    | A TrueType/OpenType font program.               |
| `face_index` | `int`                      | The face index within the program.              |
| `glyph_id`   | `int`                      | The glyph to outline.                           |
| `size_pt`    | `float`                    | The glyph size in points.                       |
| _Returns_    | `geo.Geometry &#124; None` | The outline, or `None` when the glyph has none. |

![A single glyph's outline and advance from the system font](images/geo-shape-text-get-glyph-outline.png)

*A single glyph's outline and advance from the system font*

### `get_system_font_data()`

```python
get_system_font_data(
    family: str,
    bold: bool = False,
    italic: bool = False,
) -> tuple[bytes, int]
```

Return the font data and face index of the closest system font.

The lookup follows **FontConfig** semantics: the requested family first, then generic families, then
any available face.

**Raises:** `ValueError` — When no system font is available.

| Parameter | Type                | Description                                    |
| --------- | ------------------- | ---------------------------------------------- |
| `family`  | `str`               | The font family name.                          |
| `bold`    | `bool = False`      | Prefer a bold face.                            |
| `italic`  | `bool = False`      | Prefer an italic face.                         |
| _Returns_ | `tuple[bytes, int]` | The font program and the face index within it. |

### `text_to_geometry()`

```python
text_to_geometry(
    text: str,
    font_config: geo.shape.text.FontConfig,
) -> geo.Geometry
```

Convert a text string to a Geometry containing the glyph outlines.

| Parameter     | Type                        | Description |
| ------------- | --------------------------- | ----------- |
| `text`        | `str`                       |             |
| `font_config` | `geo.shape.text.FontConfig` |             |
| _Returns_     | `geo.Geometry`              |             |

![Glyph outlines rendered as vector geometry](images/geo-shape-text-text-to-geometry.png)

*Glyph outlines rendered as vector geometry*
