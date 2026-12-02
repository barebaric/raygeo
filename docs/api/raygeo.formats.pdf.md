---
title: raygeo.formats.pdf
sidebar_label: raygeo.formats.pdf
---

![Lines, a rectangle, a cubic curve and a dashed line](images/formats-pdf-paths.png)

*Lines, a rectangle, a cubic curve and a dashed line*

![Optional-content groups imported as separate layers](images/formats-pdf-layers.png)

*Optional-content groups imported as separate layers*

![A rectangle placed through a translated form XObject](images/formats-pdf-form.png)

*A rectangle placed through a translated form XObject*

![Text drawn with an embedded Type0 font](images/formats-pdf-embedded-text.png)

*Text drawn with an embedded Type0 font*

![Base14 text drawn with a system font substitute](images/formats-pdf-system-text.png)

*Base14 text drawn with a system font substitute* PDF vector import and single-image page writing.

Reads the painted path geometry of a PDF page without a rasterizer or an external PDF library. Text
is converted to glyph outlines with the file's embedded fonts (or the closest system font when none
is embedded); images, fills and stroke widths are ignored. The result is the centre-line geometry of
every painted path, in PDF points, Y-up, in the frame of the page as it is displayed: its crop box
and rotation are applied, and content outside that page box is not returned.

Optional-content groups (PDF layers) become separate geometries, form XObjects are expanded, and
documents that need a password are rejected. What was skipped or cut off is reported as issues.

## PdfInfo

Metadata of a PDF document.

### `encrypted`

```python
encrypted: bool
```

Whether the document is encrypted.

### `height_pt`

```python
height_pt: float
```

First-page height in PDF points.

### `natural_size_mm`

```python
natural_size_mm: tuple[float, float]
```

First-page size in millimetres, as `(width, height)`.

### `page_count`

```python
page_count: int
```

The number of pages in the document.

### `title`

```python
title: Optional[str]
```

The document title from the info dictionary, if any.

### `width_pt`

```python
width_pt: float
```

First-page width in PDF points.

## PdfIssue

Content the reader skipped or approximated.

### `code`

```python
code: str
```

Lower-case identifier of the issue, such as `"dotted_lines"`, for applications that translate it
themselves.

### `detail`

```python
detail: Optional[str]
```

What the issue refers to, such as a font name.

### `message`

```python
message: str
```

The issue as an English sentence.

## PdfLayer

One optional-content group (PDF layer).

### `default_active`

```python
default_active: bool
```

Whether the layer is on in the default configuration.

### `name`

```python
name: str
```

The layer name stored in the OCG dictionary.

## PdfPage

The geometry one PDF page paints.

### `height_pt`

```python
height_pt: float
```

Page height in PDF points.

### `issues`

```python
issues: list[PdfIssue]
```

Content the reader skipped or approximated.

### `layers`

```python
layers: list[tuple[Optional[str], geo.Geometry]]
```

One geometry per optional-content layer, in painting order, as `(layer_name, geometry)` pairs.
`layer_name` is `None` for content outside any optional-content group.

### `width_pt`

```python
width_pt: float
```

Page width in PDF points.

## Functions

### `is_pdf()`

```python
is_pdf(data: bytes) -> bool
```

Return whether `data` starts with the PDF file marker.

| Parameter    | Type    | Description                                     |
| ------------ | ------- | ----------------------------------------------- |
| `data`       | `bytes` | The first bytes of the file, or the whole file. |
| _Returns_    | `bool`  |                                                 |
| _Complexity_ |         | O(1)                                            |

### `read_info()`

```python
read_info(data: bytes) -> formats.pdf.PdfInfo
```

Read the page count, first-page size and title of a PDF.

**Raises:** `ValueError` — When the document needs a password or is damaged.

| Parameter    | Type                  | Description                                                                 |
| ------------ | --------------------- | --------------------------------------------------------------------------- |
| `data`       | `bytes`               | The PDF file's bytes.                                                       |
| _Returns_    | `formats.pdf.PdfInfo` | The document metadata. The page size is the one the page is displayed with. |
| _Complexity_ |                       | O(n) where n = size of the document                                         |

### `read_layers()`

```python
read_layers(data: bytes) -> list[formats.pdf.PdfLayer]
```

List the optional-content groups (layers) of a PDF.

**Raises:** `ValueError` — When the document needs a password or is

```
damaged.
```

| Parameter    | Type                         | Description                         |
| ------------ | ---------------------------- | ----------------------------------- |
| `data`       | `bytes`                      | The PDF file's bytes.               |
| _Returns_    | `list[formats.pdf.PdfLayer]` | The layers in document order.       |
| _Complexity_ |                              | O(n) where n = size of the document |

### `read_page_geometry()`

```python
read_page_geometry(data: bytes, page_index: int = 0) -> formats.pdf.PdfPage
```

Extract the painted path geometry of one PDF page.

Coordinates are in PDF points, Y-up, in the frame of the page as it is displayed: its crop box and
rotation are applied, and content outside the page is not returned. Text is converted to glyph
outlines; images, fills and stroke widths are ignored.

**Raises:** `ValueError` — When the document needs a password, is damaged,

```
or the page does not exist.
```

| Parameter    | Type                  | Description                                                                                        |
| ------------ | --------------------- | -------------------------------------------------------------------------------------------------- |
| `data`       | `bytes`               | The PDF file's bytes.                                                                              |
| `page_index` | `int = 0`             | Zero-based page index. Defaults to the first page.                                                 |
| _Returns_    | `formats.pdf.PdfPage` | Page size, one geometry per optional-content layer, and notes about skipped or incomplete content. |
| _Complexity_ |                       | O(n) where n = size of the page's content streams                                                  |

### `write_image_page()`

```python
write_image_page(
    pixels: bytes,
    width: int,
    height: int,
    page_width_pt: float,
    page_height_pt: float,
    channels: int = 3,
) -> bytes
```

Write a one-page PDF that fills the page with an image.

`pixels` is raw 8-bit data, one byte per pixel for grayscale or three for RGB, row-major from the
top-left. The page is written at the given point size and the image is stretched to fill it.

**Raises:** `ValueError` — When the channel count or buffer size does

```
not match the dimensions.
```

| Parameter        | Type      | Description                                  |
| ---------------- | --------- | -------------------------------------------- |
| `pixels`         | `bytes`   | Raw pixel data.                              |
| `width`          | `int`     | Image width in pixels.                       |
| `height`         | `int`     | Image height in pixels.                      |
| `page_width_pt`  | `float`   | Page width in PDF points.                    |
| `page_height_pt` | `float`   | Page height in PDF points.                   |
| `channels`       | `int = 3` | Bytes per pixel: 1 for grayscale, 3 for RGB. |
| _Returns_        | `bytes`   | The PDF document's bytes.                    |
| _Complexity_     |           | O(n) where n = size of the pixel data        |
