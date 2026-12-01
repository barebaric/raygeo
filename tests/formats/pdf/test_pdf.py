import base64
import io
from pathlib import Path

import cairo
import pytest

from raygeo.formats.pdf import (
    is_pdf,
    read_info,
    read_layers,
    read_page_geometry,
    write_image_page,
)

# A 100x100 pt page with two optional-content groups, drawn with
# PyMuPDF once so the test does not depend on a PDF writer.
_LAYERS_PDF = base64.b64decode(
    "JVBERi0xLjcKJcK1wrYKJSBXcml0dGVuIGJ5IE11UERGIDEuMjguMgoKMSAwIG9i"
    "ago8PC9UeXBlL0NhdGFsb2cvUGFnZXMgMiAwIFIvSW5mbzw8L1Byb2R1Y2VyKE11"
    "UERGIDEuMjguMik+Pi9PQ1Byb3BlcnRpZXM8PC9PQ0dzWzUgMCBSIDYgMCBSXS9E"
    "PDwvT05bNSAwIFIgNiAwIFJdL09GRltdL09yZGVyWzUgMCBSIDYgMCBSXS9SQkdy"
    "b3Vwc1tdPj4+Pj4+CmVuZG9iagoKMiAwIG9iago8PC9UeXBlL1BhZ2VzL0NvdW50"
    "IDEvS2lkc1s0IDAgUl0+PgplbmRvYmoKCjMgMCBvYmoKPDwvUHJvcGVydGllczw8"
    "L01DMCA1IDAgUi9NQzEgNiAwIFI+Pj4+CmVuZG9iagoKNCAwIG9iago8PC9UeXBl"
    "L1BhZ2UvTWVkaWFCb3hbMCAwIDEwMCAxMDBdL1JvdGF0ZSAwL1Jlc291cmNlcyAz"
    "IDAgUi9QYXJlbnQgMiAwIFIvQ29udGVudHNbNyAwIFIgOCAwIFJdPj4KZW5kb2Jq"
    "Cgo1IDAgb2JqCjw8L1R5cGUvT0NHL05hbWUoTGF5ZXIgQSkvSW50ZW50Wy9WaWV3"
    "XS9Vc2FnZTw8L0NyZWF0b3JJbmZvPDwvQ3JlYXRvcihQeU11UERGKS9TdWJ0eXBl"
    "L0FydHdvcms+Pj4+Pj4KZW5kb2JqCgo2IDAgb2JqCjw8L1R5cGUvT0NHL05hbWUo"
    "TGF5ZXIgQikvSW50ZW50Wy9WaWV3XS9Vc2FnZTw8L0NyZWF0b3JJbmZvPDwvQ3Jl"
    "YXRvcihQeU11UERGKS9TdWJ0eXBlL0FydHdvcms+Pj4+Pj4KZW5kb2JqCgo3IDAg"
    "b2JqCjw8L0xlbmd0aCA0ND4+CnN0cmVhbQoKcQovT0MgL01DMCBCREMKMTAgOTAg"
    "bQo5MCA5MCBsCjAgRyBTCkVNQwpRCgplbmRzdHJlYW0KZW5kb2JqCgo4IDAgb2Jq"
    "Cjw8L0xlbmd0aCA0ND4+CnN0cmVhbQoKcQovT0MgL01DMSBCREMKMTAgODAgbQo5"
    "MCAxMCBsCjAgRyBTCkVNQwpRCgplbmRzdHJlYW0KZW5kb2JqCgp4cmVmCjAgOQow"
    "MDAwMDAwMDAwIDY1NTM1IGYgCjAwMDAwMDAwNDIgMDAwMDAgbiAKMDAwMDAwMDIx"
    "MyAwMDAwMCBuIAowMDAwMDAwMjY1IDAwMDAwIG4gCjAwMDAwMDAzMjEgMDAwMDAg"
    "biAKMDAwMDAwMDQzNCAwMDAwMCBuIAowMDAwMDAwNTUxIDAwMDAwIG4gCjAwMDAw"
    "MDA2NjggMDAwMDAgbiAKMDAwMDAwMDc2MSAwMDAwMCBuIAoKdHJhaWxlcgo8PC9T"
    "aXplIDkvUm9vdCAxIDAgUi9JRFs8NDQxNTA1MzlDMjhGMEZDMjhDNUZDM0ExMTgx"
    "Mjc0MUE+PEZBRjU2M0REQjBGNkVDNEUwMTAyQzUyRDExNzYxRDdGPl0+PgpzdGFy"
    "dHhyZWYKODU0CiUlRU9GCg=="
)

# A 200x150 pt page that places a 100x100 pt rectangle through a nested
# form XObject and a translation matrix.
_FORM_PDF = base64.b64decode(
    "JVBERi0xLjcKJcK1wrYKJSBXcml0dGVuIGJ5IE11UERGIDEuMjguMgoKMSAwIG9i"
    "ago8PC9UeXBlL0NhdGFsb2cvUGFnZXMgMiAwIFIvSW5mbzw8L1Byb2R1Y2VyKE11"
    "UERGIDEuMjguMik+Pj4+CmVuZG9iagoKMiAwIG9iago8PC9UeXBlL1BhZ2VzL0Nv"
    "dW50IDEvS2lkc1s0IDAgUl0+PgplbmRvYmoKCjMgMCBvYmoKPDwvWE9iamVjdDw8"
    "L2Z6RnJtMCA3IDAgUj4+Pj4KZW5kb2JqCgo0IDAgb2JqCjw8L1R5cGUvUGFnZS9N"
    "ZWRpYUJveFswIDAgMjAwIDE1MF0vUm90YXRlIDAvUmVzb3VyY2VzIDMgMCBSL1Bh"
    "cmVudCAyIDAgUi9Db250ZW50c1s4IDAgUl0+PgplbmRvYmoKCjUgMCBvYmoKPDwv"
    "RXh0R1N0YXRlPDwvYTA8PC9DQSAxL2NhIDE+Pj4+Pj4KZW5kb2JqCgo2IDAgb2Jq"
    "Cjw8L1R5cGUvWE9iamVjdC9TdWJ0eXBlL0Zvcm0vQkJveFswIDAgMTAwIDEwMF0v"
    "TWF0cml4WzEgMCAwIDEgMCAwXS9SZXNvdXJjZXMgNSAwIFIvTGVuZ3RoIDczL0Zp"
    "bHRlci9GbGF0ZURlY29kZT4+CnN0cmVhbQp42jNUMABCXUMgYWhgoJCcy1XIZQAW"
    "C3JX0E80UEgv5jJSKAeKeQFxFld0rIKBnoFCCpehgYIvUAsIWYBRUapCMFcgFwCK"
    "pRARCmVuZHN0cmVhbQplbmRvYmoKCjcgMCBvYmoKPDwvVHlwZS9YT2JqZWN0L1N1"
    "YnR5cGUvRm9ybS9CQm94WzAgMCAxMDAgMTAwXS9NYXRyaXhbMSAwIDAgMSAyMCAy"
    "MF0vUmVzb3VyY2VzPDwvWE9iamVjdDw8L2Z1bGxwYWdlIDYgMCBSPj4+Pi9MZW5n"
    "dGggMTI+PgpzdHJlYW0KL2Z1bGxwYWdlIERvCmVuZHN0cmVhbQplbmRvYmoKCjgg"
    "MCBvYmoKPDwvTGVuZ3RoIDE2Pj4Kc3RyZWFtCiBxIC9mekZybTAgRG8gUSAKZW5k"
    "c3RyZWFtCmVuZG9iagoKeHJlZgowIDkKMDAwMDAwMDAwMCA2NTUzNSBmIAowMDAw"
    "MDAwMDQyIDAwMDAwIG4gCjAwMDAwMDAxMjAgMDAwMDAgbiAKMDAwMDAwMDE3MiAw"
    "MDAwMCBuIAowMDAwMDAwMjE4IDAwMDAwIG4gCjAwMDAwMDAzMjUgMDAwMDAgbiAK"
    "MDAwMDAwMDM3NyAwMDAwMCBuIAowMDAwMDAwNTk4IDAwMDAwIG4gCjAwMDAwMDA3"
    "NjYgMDAwMDAgbiAKCnRyYWlsZXIKPDwvU2l6ZSA5L1Jvb3QgMSAwIFIvSURbPEMz"
    "OTJDMkI1QzI4MTBEMDY2OUMzQUY3NEMzQjJDM0E4PjxEMTE4MDk2MTdGRjc2ODcy"
    "MEFBMTA4MjMwNkRDQ0M4Qj5dPj4Kc3RhcnR4cmVmCjgzMQolJUVPRgo="
)

# A 100x50 pt PDF with an AES-256 user password.
_ENCRYPTED_PDF = base64.b64decode(
    "JVBERi0xLjcKJcK1wrYKJSBXcml0dGVuIGJ5IE11UERGIDEuMjguMgoKMSAwIG9i"
    "ago8PC9UeXBlL0NhdGFsb2cvUGFnZXMgMiAwIFIvSW5mbzw8L1Byb2R1Y2VyPDUw"
    "RTBFOTJDQUU1NEU1OTYwMkY1NzExMzgyMDRENEFEOEQ5ODBDQ0M5QjY4MzNDREEw"
    "ODhDQTRCN0EyQTM1NDM+Pj4+PgplbmRvYmoKCjIgMCBvYmoKPDwvVHlwZS9QYWdl"
    "cy9Db3VudCAxL0tpZHNbNCAwIFJdPj4KZW5kb2JqCgozIDAgb2JqCjw8Pj4KZW5k"
    "b2JqCgo0IDAgb2JqCjw8L1R5cGUvUGFnZS9NZWRpYUJveFswIDAgMTAwIDUwXS9S"
    "b3RhdGUgMC9SZXNvdXJjZXMgMyAwIFIvUGFyZW50IDIgMCBSPj4KZW5kb2JqCgp4"
    "cmVmCjAgNQowMDAwMDAwMDAwIDY1NTM1IGYgCjAwMDAwMDAwNDIgMDAwMDAgbiAK"
    "MDAwMDAwMDE3MiAwMDAwMCBuIAowMDAwMDAwMjI0IDAwMDAwIG4gCjAwMDAwMDAy"
    "NDUgMDAwMDAgbiAKCnRyYWlsZXIKPDwvU2l6ZSA1L1Jvb3QgMSAwIFIvSURbPDIx"
    "QzNCNzc1MjBDMkIzQzI5OUMyODQyREMzOERDMzhCPjxGNjc4RjM2NEY1MjAwNEJD"
    "MEQ1NEU1MDM2NjcwQzYzRD5dL0VuY3J5cHQ8PC9GaWx0ZXIvU3RhbmRhcmQvUiA2"
    "L1YgNS9MZW5ndGggMjU2L1AgLTQvRW5jcnlwdE1ldGFkYXRhIHRydWUvU3RtRi9T"
    "dGRDRi9TdHJGL1N0ZENGL0NGPDwvU3RkQ0Y8PC9BdXRoRXZlbnQvRG9jT3Blbi9D"
    "Rk0vQUVTVjMvTGVuZ3RoIDMyPj4+Pi9PPEU0NEYyNjkzNDJGRUU3MkJFNzE1QUE3"
    "MTVEQ0VDM0JDMzg5MUY2QTQ4RUNGRUMxRTZEMkJEOEIyRkEzNkU5NzAwMDdEMzM3"
    "Rjc3REJCRjA0Qjg0QzY0MjQ0MzdFM0I4Nj4vVTw5NDIzNUI0QjU1RTFDOTMxOUY0"
    "MTcxRjNEMkY4MjVGRTNDMDVCM0FFNjhBNzU5REZGNEQ4MjNFNTc3NTc4MUI4RkQ2"
    "NTM2Rjg0RDU1NDI1NkFENTJBRTg4RDU4ODI4REQ+L09FPEY5RjFCNjM4NDdGMDMz"
    "ODdEMTgyOTI0QjM4ODIyOTkyMDZGQTFFNzkxRUYzQTE5N0MyMjlFQTIyQjQ1RkND"
    "QTM+L1VFPDgxREM2RjgzREQ4REM4OTBEMTU3RENDOTdGMkU3MDA2NzgyQUM4RTdF"
    "OEE3NTA5NTVENEQ4MUM5NjM3REI1OUY+L1Blcm1zPDYzQzQxNTU5OTNDRTBGNjU5"
    "REQ5NkY0NEQ2MTA4QjRBPj4+Pj4Kc3RhcnR4cmVmCjMzNQolJUVPRgo="
)


def _pdf(draw, width=100, height=100, title=None):
    buffer = io.BytesIO()
    surface = cairo.PDFSurface(buffer, width, height)
    if title is not None:
        surface.set_metadata(cairo.PDF_METADATA_TITLE, title)
    context = cairo.Context(surface)
    context.set_source_rgb(0, 0, 0)
    draw(context)
    surface.finish()
    return buffer.getvalue()


def test_is_pdf():
    assert is_pdf(_pdf(lambda _: None))
    assert not is_pdf(b"not a pdf")


def test_read_info_returns_size_and_title():
    info = read_info(_pdf(lambda _: None, title="Drawing"))

    assert info.page_count == 1
    assert info.width_pt == pytest.approx(100)
    assert info.height_pt == pytest.approx(100)
    assert info.title == "Drawing"
    assert info.encrypted is False
    assert info.natural_size_mm == pytest.approx(
        (100 * 25.4 / 72, 100 * 25.4 / 72)
    )


def test_line_geometry_is_in_points_y_up():
    def draw(context):
        context.move_to(10, 10)
        context.line_to(90, 90)
        context.stroke()

    page = read_page_geometry(_pdf(draw))

    assert page.width_pt == pytest.approx(100)
    assert page.height_pt == pytest.approx(100)
    assert page.issues == []
    assert len(page.layers) == 1
    name, geometry = page.layers[0]
    assert name is None
    assert geometry.rect() == pytest.approx((10, 10, 90, 90))


def test_rectangle_and_bezier_are_extracted():
    def draw(context):
        context.rectangle(10, 10, 80, 80)
        context.stroke()
        context.move_to(10, 50)
        context.curve_to(30, 10, 70, 90, 90, 50)
        context.stroke()

    page = read_page_geometry(_pdf(draw))
    _name, geometry = page.layers[0]

    assert geometry.rect() == pytest.approx((10, 10, 90, 90), abs=1e-6)


def test_dashed_line_is_split_into_segments():
    def draw(context):
        context.set_dash([10, 5], 0)
        context.move_to(10, 50)
        context.line_to(90, 50)
        context.stroke()

    page = read_page_geometry(_pdf(draw))
    _name, geometry = page.layers[0]

    assert len(geometry.data) == 12
    assert geometry.rect() == pytest.approx((10, 50, 90, 50))


def test_read_layers_and_ocg_geometry():
    assert [layer.name for layer in read_layers(_LAYERS_PDF)] == [
        "Layer A",
        "Layer B",
    ]
    assert all(layer.default_active for layer in read_layers(_LAYERS_PDF))

    page = read_page_geometry(_LAYERS_PDF)
    geometries = dict(page.layers)
    assert set(geometries) == {"Layer A", "Layer B"}
    assert geometries["Layer A"].rect() == pytest.approx((10, 90, 90, 90))
    assert geometries["Layer B"].rect() == pytest.approx((10, 10, 90, 80))


def test_form_xobject_matrix_is_applied():
    page = read_page_geometry(_FORM_PDF)

    assert page.width_pt == pytest.approx(200)
    assert page.height_pt == pytest.approx(150)
    assert len(page.layers) == 1
    _name, geometry = page.layers[0]
    assert geometry.rect() == pytest.approx((30, 30, 110, 110))


ASSETS = Path(__file__).parent / "assets"


def _draw_text(context, x=20.0, y=50.0, size=20.0):
    context.select_font_face(
        "sans-serif",
        cairo.FONT_SLANT_NORMAL,
        cairo.FONT_WEIGHT_NORMAL,
    )
    context.set_font_size(size)
    context.move_to(x, y)
    context.show_text("Hello PDF")


def test_text_outlines_are_extracted():
    page = read_page_geometry(
        _pdf(lambda context: _draw_text(context), width=200, height=100)
    )

    assert page.issues == []
    _name, geometry = page.layers[0]
    assert not geometry.is_empty()
    x0, y0, x1, y1 = geometry.rect()
    assert 20 <= x0 <= 24
    assert 110 <= x1 <= 116
    assert 45 <= y0 <= 52
    assert 60 <= y1 <= 70


def test_text_position_follows_the_text_matrix():
    first = read_page_geometry(
        _pdf(
            lambda context: _draw_text(context, x=20),
            width=200,
            height=100,
        )
    ).layers[0][1]
    second = read_page_geometry(
        _pdf(
            lambda context: _draw_text(context, x=70),
            width=200,
            height=100,
        )
    ).layers[0][1]

    assert second.rect()[0] - first.rect()[0] == pytest.approx(50, abs=1)


def test_text_with_a_base14_font_uses_the_system_font():
    data = (ASSETS / "text-base14.pdf").read_bytes()
    page = read_page_geometry(data)

    assert page.issues == []
    x0, y0, x1, y1 = page.layers[0][1].rect()
    assert x0 == pytest.approx(21.96, abs=0.5)
    assert x1 == pytest.approx(114.86, abs=1)
    assert y0 == pytest.approx(49.71, abs=0.5)
    assert y1 == pytest.approx(65.2, abs=0.5)


def test_text_with_a_type0_identity_font_uses_embedded_glyphs():
    data = (ASSETS / "text-type0.pdf").read_bytes()
    page = read_page_geometry(data)

    assert page.issues == []
    x0, y0, x1, y1 = page.layers[0][1].rect()
    assert x0 == pytest.approx(21.96, abs=0.5)
    assert x1 == pytest.approx(114.86, abs=1)
    assert y0 == pytest.approx(49.71, abs=0.5)
    assert y1 == pytest.approx(65.2, abs=0.5)


def test_encrypted_pdf_is_rejected():
    with pytest.raises(ValueError, match="encrypted"):
        read_info(_ENCRYPTED_PDF)
    with pytest.raises(ValueError, match="encrypted"):
        read_layers(_ENCRYPTED_PDF)
    with pytest.raises(ValueError, match="encrypted"):
        read_page_geometry(_ENCRYPTED_PDF)


def test_write_image_page_round_trips_size():
    pixels = bytes([255, 0, 0] * 4)
    data = write_image_page(pixels, 2, 2, 72, 36, 3)

    info = read_info(data)
    assert info.page_count == 1
    assert info.width_pt == pytest.approx(72)
    assert info.height_pt == pytest.approx(36)


def test_write_image_page_supports_grayscale():
    data = write_image_page(bytes([255] * 4), 2, 2, 72, 36, 1)

    info = read_info(data)
    assert info.width_pt == pytest.approx(72)
    assert info.height_pt == pytest.approx(36)


def test_read_page_rejects_missing_page():
    with pytest.raises(ValueError, match="does not exist"):
        read_page_geometry(_pdf(lambda _: None), 3)
