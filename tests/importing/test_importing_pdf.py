import io
from pathlib import Path

import cairo
import pytest

from raygeo.importing import (
    ImportMode,
    ImportSpec,
    LayerImportMode,
    import_pdf,
)

ASSETS = Path(__file__).parent.parent / "formats" / "pdf" / "assets"

POINTS_TO_MM = 25.4 / 72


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


def _line(context):
    context.move_to(10, 10)
    context.line_to(90, 90)
    context.stroke()


def test_import_pdf_reports_manifest_and_parsed_document():
    result = import_pdf(_pdf(_line, title="Drawing"))

    assert result.errors == []
    assert result.manifest.title == "Drawing"
    assert result.manifest.natural_size_mm == pytest.approx(
        (100 * POINTS_TO_MM, 100 * POINTS_TO_MM)
    )
    assert result.manifest.layers == []

    parsed = result.parsed
    assert parsed is not None
    assert parsed.document_bounds == pytest.approx((0, 0, 100, 100))
    assert parsed.native_unit_to_mm == pytest.approx(POINTS_TO_MM)
    assert parsed.is_y_down is False
    assert [layer.layer_id for layer in parsed.layers] == ["__default__"]
    assert parsed.world_frame_of_reference == pytest.approx(
        (0, 0, 100 * POINTS_TO_MM, 100 * POINTS_TO_MM)
    )


def test_import_pdf_vectorizes_and_lays_out_one_item():
    result = import_pdf(_pdf(_line))

    vectorized = result.vectorized
    assert vectorized is not None
    geometries = dict(vectorized.geometries_by_layer)
    assert set(geometries) == {"__default__"}
    assert geometries["__default__"].rect() == pytest.approx((10, 10, 90, 90))

    assert len(result.layout) == 1
    item = result.layout[0]
    assert item.layer_id == "__default__"
    assert item.crop_window == pytest.approx((0, 0, 100, 100))
    scale = item.world_matrix.get_abs_scale()
    assert scale == pytest.approx((100 * POINTS_TO_MM, 100 * POINTS_TO_MM))

    origin = item.normalization_matrix.transform_point(0, 0)
    far = item.normalization_matrix.transform_point(100, 100)
    assert origin == pytest.approx((0, 0))
    assert far == pytest.approx((1, 1))


def test_import_pdf_flatten_merges_the_layers():
    spec = ImportSpec(layer_import_mode=LayerImportMode.FLATTEN)
    result = import_pdf(_pdf(_line), spec)

    assert result.vectorized is not None
    assert len(result.vectorized.geometries_by_layer) == 1
    assert len(result.layout) == 1
    assert result.layout[0].layer_id is None


def test_import_pdf_unknown_layer_filter_falls_back_to_document():
    spec = ImportSpec(active_layer_ids=["missing"])
    result = import_pdf(_pdf(_line), spec)

    assert result.vectorized is not None
    assert result.vectorized.geometries_by_layer == []
    assert len(result.layout) == 1
    assert result.layout[0].layer_id is None
    assert result.layout[0].crop_window == pytest.approx((0, 0, 100, 100))


def test_import_pdf_trace_mode_is_not_part_of_the_reader():
    result = import_pdf(_pdf(_line), ImportSpec(mode=ImportMode.TRACE))

    assert result.parsed is None
    assert result.vectorized is None
    assert result.layout == []
    assert len(result.errors) == 1


def test_import_pdf_with_no_geometry_reports_empty_default_layer():
    result = import_pdf(_pdf(lambda _: None))

    assert result.errors == []
    assert result.parsed is not None
    vectorized = result.vectorized
    assert vectorized is not None
    geometries = dict(vectorized.geometries_by_layer)
    assert set(geometries) == {"__default__"}
    assert geometries["__default__"].is_empty()
    assert len(result.layout) == 1
    assert result.layout[0].layer_id == "__default__"
    assert [notice.code for notice in result.warnings] == [
        "no_vector_geometry"
    ]


def test_import_pdf_includes_text_outlines():
    def draw(context):
        context.select_font_face("sans-serif")
        context.set_font_size(20)
        context.move_to(20, 50)
        context.show_text("Hello PDF")

    result = import_pdf(_pdf(draw, width=200, height=100))

    assert result.errors == []
    assert result.vectorized is not None
    geometry = dict(result.vectorized.geometries_by_layer)["__default__"]
    assert not geometry.is_empty()
    assert geometry.rect()[2] > 100


def test_import_pdf_rejects_invalid_data():
    result = import_pdf(b"not a pdf")

    assert result.parsed is None
    assert result.vectorized is None
    assert result.layout == []
    assert len(result.errors) == 1


def test_import_pdf_reports_structured_notices():
    from pdfbuild_helper import raw_pdf

    result = import_pdf(raw_pdf(b"10 10 m @@@ 190 190 l S"))

    assert result.errors == []
    assert [notice.code for notice in result.warnings] == ["content_damaged"]
    assert result.warnings[0].message


def test_import_pdf_reports_a_missing_page():
    from pdfbuild_helper import raw_pdf

    result = import_pdf(raw_pdf(b"", pages=0))

    assert result.parsed is None
    assert [notice.code for notice in result.errors] == ["no_pages"]


def test_import_pdf_flatten_honors_the_layer_filter():
    data = (ASSETS / "layers.pdf").read_bytes()

    everything = import_pdf(
        data, ImportSpec(layer_import_mode=LayerImportMode.FLATTEN)
    )
    merged = import_pdf(
        data,
        ImportSpec(
            active_layer_ids=["Layer A"],
            layer_import_mode=LayerImportMode.FLATTEN,
        ),
    )

    assert everything.vectorized is not None
    assert merged.vectorized is not None
    all_commands = dict(everything.vectorized.geometries_by_layer)[
        "__default__"
    ].rect()
    layer_a = dict(merged.vectorized.geometries_by_layer)["__default__"].rect()
    assert layer_a[1] == pytest.approx(90)
    assert all_commands[1] == pytest.approx(10)
