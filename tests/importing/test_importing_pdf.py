import io
import sys
from pathlib import Path

import cairo
import pytest

from raygeo.importing import (
    ImportMode,
    ImportNoticeCode,
    ImportSpec,
    LayerImportMode,
    import_pdf,
)

ASSETS = Path(__file__).parent.parent / "formats" / "pdf" / "assets"
HELPERS = Path(__file__).parent.parent / "formats" / "pdf"
sys.path.insert(0, str(HELPERS))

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
    assert item.layer_ids == ["__default__"]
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
    assert result.layout[0].layer_ids == []


def test_import_pdf_unknown_layer_filter_falls_back_to_document():
    spec = ImportSpec(active_layer_ids=["missing"])
    result = import_pdf(_pdf(_line), spec)

    assert result.vectorized is not None
    assert result.vectorized.geometries_by_layer == []
    assert len(result.layout) == 1
    assert result.layout[0].layer_ids == []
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
    assert result.layout[0].layer_ids == ["__default__"]
    assert [notice.code for notice in result.warnings] == [
        ImportNoticeCode.NO_VECTOR_GEOMETRY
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
    assert [notice.code for notice in result.warnings] == [
        ImportNoticeCode.CONTENT_DAMAGED
    ]
    assert result.warnings[0].message


def test_import_pdf_reports_a_missing_page():
    from pdfbuild_helper import raw_pdf

    result = import_pdf(raw_pdf(b"", pages=0))

    assert result.parsed is None
    assert [notice.code for notice in result.errors] == [
        ImportNoticeCode.NO_PAGES
    ]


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


def _form_pdf(content=b"/Fm0 Do", matrix=b"[1 0 0 1 20 20]"):
    import formbuild_helper

    return formbuild_helper.pdf(
        {
            **formbuild_helper.page(
                resources=b"<< /XObject << /Fm0 5 0 R >> >>",
                contents=content,
            ),
            5: formbuild_helper.form(b"50 50 m 60 60 l S", matrix=matrix),
        }
    )


def test_import_pdf_lays_a_form_out_as_a_group():
    result = import_pdf(_form_pdf())

    assert len(result.layout) == 1
    item = result.layout[0]
    assert item.layer_ids == ["__default__"]
    assert item.node_id == "pdf-form-0"
    assert item.node_name == "Fm0"
    assert item.as_group
    assert item.geometry is not None
    assert item.geometry.rect() == pytest.approx((70, 70, 80, 80))


def test_import_pdf_keeps_the_content_outside_forms_as_its_own_item():
    result = import_pdf(_form_pdf(content=b"0 0 m 10 10 l S /Fm0 Do"))

    own, form = result.layout
    assert own.node_id is None
    assert own.geometry is not None
    assert own.geometry.rect() == pytest.approx((0, 0, 10, 10))
    assert form.node_id == "pdf-form-0"


def test_import_pdf_flatten_keeps_a_form_merged():
    result = import_pdf(
        _form_pdf(), ImportSpec(layer_import_mode=LayerImportMode.FLATTEN)
    )

    assert len(result.layout) == 1
    assert result.layout[0].node_id is None


def test_import_pdf_without_forms_lays_out_one_item_per_layer():
    result = import_pdf((ASSETS / "layers.pdf").read_bytes())

    assert [item.layer_ids for item in result.layout] == [
        ["Layer A"],
        ["Layer B"],
    ]
    assert [item.node_id for item in result.layout] == [None, None]


def test_import_pdf_form_item_covers_the_layer_geometry():
    result = import_pdf(_form_pdf())

    assert result.vectorized is not None
    layer = dict(result.vectorized.geometries_by_layer)["__default__"]
    item = result.layout[0]
    assert item.geometry is not None
    assert item.geometry.rect() == pytest.approx(layer.rect())


def test_import_pdf_reports_the_forms_as_a_tree():
    """Each form is one node, with the forms it paints nested in it."""
    result = import_pdf((ASSETS / "nested-forms.pdf").read_bytes())

    assert result.vectorized is not None
    nodes = result.vectorized.nodes
    assert nodes
    outer = nodes[0]
    assert outer.name is not None
    assert outer.children


def test_import_pdf_a_layer_lists_the_nodes_it_covers():
    result = import_pdf(_form_pdf())

    assert result.vectorized is not None
    covered = dict(result.vectorized.layer_node_ids)
    assert "pdf-form-0" in covered["__default__"]


def test_import_pdf_a_form_is_one_item_whatever_layers_it_draws_on():
    """A form is a unit, so it is one item, not one per layer."""
    result = import_pdf((ASSETS / "nested-forms.pdf").read_bytes())

    forms = [item for item in result.layout if item.as_group]
    assert forms
    for item in forms:
        assert len(item.layer_ids) >= 1
