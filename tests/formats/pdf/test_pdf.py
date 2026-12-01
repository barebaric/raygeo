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

ASSETS = Path(__file__).parent / "assets"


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
    data = (ASSETS / "layers.pdf").read_bytes()
    assert [layer.name for layer in read_layers(data)] == [
        "Layer A",
        "Layer B",
    ]
    assert all(layer.default_active for layer in read_layers(data))

    page = read_page_geometry(data)
    geometries = dict(page.layers)
    assert set(geometries) == {"Layer A", "Layer B"}
    assert geometries["Layer A"].rect() == pytest.approx((10, 90, 90, 90))
    assert geometries["Layer B"].rect() == pytest.approx((10, 10, 90, 80))


def test_form_xobject_matrix_is_applied():
    data = (ASSETS / "form.pdf").read_bytes()
    page = read_page_geometry(data)

    assert page.width_pt == pytest.approx(200)
    assert page.height_pt == pytest.approx(150)
    assert len(page.layers) == 1
    _name, geometry = page.layers[0]
    assert geometry.rect() == pytest.approx((30, 30, 110, 110))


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
    assert 15 <= x0 <= 30
    assert x1 > 80
    assert 45 <= y0 <= 55
    assert 58 <= y1 <= 75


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
    assert 15 <= x0 <= 30
    assert x1 > 80
    assert 45 <= y0 <= 55
    assert 58 <= y1 <= 75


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
    data = (ASSETS / "encrypted.pdf").read_bytes()
    with pytest.raises(ValueError, match="encrypted"):
        read_info(data)
    with pytest.raises(ValueError, match="encrypted"):
        read_layers(data)
    with pytest.raises(ValueError, match="encrypted"):
        read_page_geometry(data)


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
