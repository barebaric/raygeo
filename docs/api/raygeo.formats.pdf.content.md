---
title: raygeo.formats.pdf.content
sidebar_label: raygeo.formats.pdf.content
---

Extracting the painted geometry of a PDF page.

The page content stream is interpreted directly: paths, dash patterns, form XObjects and
optional-content groups are extracted, and text is converted to glyph outlines. Images, fills and
stroke widths are ignored. Coordinates are in PDF points, Y-up, in the frame of the page as it is
displayed: its crop box and rotation are applied, and content outside the page is not returned.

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

## PdfPage

The geometry one PDF page paints.

### `height_pt`

```python
height_pt: float
```

Page height in PDF points, as displayed.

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

Page width in PDF points, as displayed.

## Functions

### `read_page_geometry()`

```python
read_page_geometry(
    data: bytes,
    page_index: int = 0,
) -> formats.pdf.content.PdfPage
```

Extract the painted path geometry of one PDF page.

Coordinates are in PDF points, Y-up, in the frame of the page as it is displayed: its crop box and
rotation are applied, and content outside the page is not returned. Text is converted to glyph
outlines; images, fills and stroke widths are ignored.

**Raises:** `ValueError` — When the document needs a password, is damaged,

```
or the page does not exist.
```

| Parameter    | Type                          | Description                                                                                        |
| ------------ | ----------------------------- | -------------------------------------------------------------------------------------------------- |
| `data`       | `bytes`                       | The PDF file's bytes.                                                                              |
| `page_index` | `int = 0`                     | Zero-based page index. Defaults to the first page.                                                 |
| _Returns_    | `formats.pdf.content.PdfPage` | Page size, one geometry per optional-content layer, and notes about skipped or incomplete content. |
| _Complexity_ |                               | O(n) where n = size of the page's content streams                                                  |
