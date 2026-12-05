import io
from pathlib import Path

import cairo
import formbuild_helper
import pytest

from raygeo.formats.pdf.content import (
    read_page_geometry,
    read_page_geometry_with_forms,
)
from raygeo.formats.pdf.info import is_pdf, read_info, read_layers
from raygeo.formats.pdf.writer import write_image_page
from raygeo.geo import Geometry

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


def _raw_pdf(
    content,
    mediabox=(0, 0, 200, 200),
    page_extra=b"",
    catalog_extra=b"",
    info=b"",
):
    """A minimal one-page PDF with a hand-written content stream."""
    objects = {
        1: b"<< /Type /Catalog /Pages 2 0 R" + catalog_extra + b">>",
        2: b"<< /Type /Pages /Kids [3 0 R] /Count 1>>",
        3: b"<< /Type /Page /Parent 2 0 R /MediaBox ["
        + b" ".join(str(value).encode() for value in mediabox)
        + b"] /Resources <<>> /Contents 4 0 R "
        + page_extra
        + b">>",
        4: b"<< /Length "
        + str(len(content)).encode()
        + b">>\nstream\n"
        + content
        + b"\nendstream",
    }
    out = bytearray(b"%PDF-1.7\n")
    offsets = {}
    for number in sorted(objects):
        offsets[number] = len(out)
        out += f"{number} 0 obj\n".encode() + objects[number] + b"\nendobj\n"
    if info:
        offsets[5] = len(out)
        out += b"5 0 obj\n" + info + b"\nendobj\n"
    xref = len(out)
    largest = max(offsets) + 1
    out += f"xref\n0 {largest}\n".encode() + b"0000000000 65535 f \n"
    for number in range(1, largest):
        if number in offsets:
            out += f"{offsets[number]:010d} 00000 n \n".encode()
        else:
            out += b"0000000000 65535 f \n"
    trailer = b"trailer\n<< /Size " + str(largest).encode() + b" /Root 1 0 R"
    if info:
        trailer += b" /Info 5 0 R"
    trailer += b" >>\nstartxref\n" + str(xref).encode() + b"\n%%EOF\n"
    out += trailer
    return bytes(out)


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

    assert [issue.code for issue in page.issues] == ["font_not_embedded"]
    assert page.issues[0].detail is not None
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


def _runs_x(commands, y, height, tolerance=0.15):
    """Visible x intervals of the geometry crossing ``y``, in page space."""
    pieces = []
    point = None
    start = None
    for command in commands:
        kind = command[0]
        if kind == "M":
            point, start = (command[1], command[2]), (command[1], command[2])
        elif kind == "L":
            end = (command[1], command[2])
            if (
                point is not None
                and abs(point[1] - y) < tolerance
                and abs(end[1] - y) < tolerance
            ):
                pieces.append((min(point[0], end[0]), max(point[0], end[0])))
            point = end
        elif kind == "B":
            point = (command[1], command[2])
        elif kind in ("Z", "C") and start is not None:
            point = start
    pieces.sort()
    merged = []
    for piece in pieces:
        if merged and piece[0] <= merged[-1][1] + 0.75:
            merged[-1] = (merged[-1][0], max(merged[-1][1], piece[1]))
        else:
            merged.append(list(piece))
    return [tuple(piece) for piece in merged]


def test_dash_phase_is_measured_from_the_pattern_start():
    def draw(context):
        context.set_dash([10, 5], 12)
        context.move_to(10, 50)
        context.line_to(190, 50)
        context.stroke()

    page = read_page_geometry(_pdf(draw, width=200, height=100))
    runs = _runs_x(page.layers[0][1].to_dict()["commands"], 50, 100)
    assert runs[0] == (13, 23)


def test_odd_dash_pattern_alternates_across_cycles():
    def draw(context):
        context.set_dash([3, 2, 1])
        context.move_to(10, 50)
        context.line_to(190, 50)
        context.stroke()

    page = read_page_geometry(_pdf(draw, width=200, height=100))
    runs = _runs_x(page.layers[0][1].to_dict()["commands"], 50, 100)
    assert len(runs) == 45
    assert page.layers[0][1].distance() == pytest.approx(90)


def test_fill_only_paths_ignore_the_dash_pattern():
    def draw(context):
        context.set_dash([1, 9])
        context.rectangle(10, 10, 80, 80)
        context.fill()

    page = read_page_geometry(_pdf(draw))
    geometry = page.layers[0][1]
    assert len(geometry.to_dict()["commands"]) == 5
    assert geometry.is_closed(1e-6)


def test_dashed_rectangle_keeps_all_sides():
    def draw(context):
        context.set_dash([10, 5])
        context.rectangle(10, 10, 80, 80)
        context.stroke()

    page = read_page_geometry(_pdf(draw))
    geometry = page.layers[0][1]
    assert geometry.rect() == pytest.approx((10, 10, 90, 90))
    assert geometry.distance() == pytest.approx(4 * 80 * 2 / 3, rel=0.01)


def test_dotted_lines_are_reported_as_skipped():
    def draw(context):
        context.set_line_cap(cairo.LINE_CAP_ROUND)
        context.set_dash([0, 6])
        context.move_to(10, 50)
        context.line_to(90, 50)
        context.stroke()

    page = read_page_geometry(_pdf(draw))
    assert page.layers[0][1].is_empty()
    assert [issue.code for issue in page.issues] == ["dotted_lines"]


def test_all_zero_dash_draws_a_solid_line():
    data = _raw_pdf(b"[0 0] 0 d 10 50 m 190 50 l S", mediabox=(0, 0, 200, 100))
    page = read_page_geometry(data)
    assert len(page.layers[0][1].to_dict()["commands"]) == 2


def test_dash_pattern_from_an_extgstate():
    data = _raw_pdf(
        b"/GS1 gs 10 50 m 190 50 l S",
        mediabox=(0, 0, 200, 100),
        page_extra=(
            b"/Resources << /ExtGState << /GS1 << /Type /ExtGState "
            b"/LW 2 /D [[10 5] 0] >> >> >>"
        ),
    )
    page = read_page_geometry(data)
    runs = _runs_x(page.layers[0][1].to_dict()["commands"], 50, 100)
    assert len(runs) == 12


def test_close_then_v_continues_from_the_subpath_start():
    data = _raw_pdf(
        b"10 10 m 100 100 l h 60 60 100 20 v S", mediabox=(0, 0, 200, 200)
    )
    page = read_page_geometry(data)
    curves = [
        command
        for command in page.layers[0][1].to_dict()["commands"]
        if command[0] == "B"
    ]
    assert len(curves) == 1
    assert curves[0][4] == pytest.approx(10)
    assert curves[0][5] == pytest.approx(10)


def test_content_after_an_unreadable_token_is_recovered():
    data = _raw_pdf(
        b"10 10 m @@@ 190 190 l S 10 20 m 190 20 l S",
        mediabox=(0, 0, 200, 200),
    )
    page = read_page_geometry(data)
    commands = page.layers[0][1].to_dict()["commands"]
    assert len(commands) == 4
    issues = {issue.code: issue for issue in page.issues}
    assert "content_damaged" in issues
    assert issues["content_damaged"].detail is not None
    assert "token" in issues["content_damaged"].message


def test_form_xobject_is_placed_in_its_layer():
    def stream(body):
        return (
            b"<< /Length "
            + str(len(body)).encode()
            + b">>\nstream\n"
            + body
            + b"\nendstream"
        )

    objects = {
        1: b"<< /Type /Catalog /Pages 2 0 R /OCProperties << /OCGs [6 0 R] "
        b"/D << /ON [6 0 R] >> >> >>",
        2: b"<< /Type /Pages /Kids [3 0 R] /Count 1>>",
        3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 200] /Resources"
        b" << /XObject << /Fm0 5 0 R >> >> /Contents 4 0 R>>",
        4: stream(b"/Fm0 Do"),
        5: b"<< /Type /XObject /Subtype /Form /BBox [0 0 100 100] /OC 6 0 R "
        b"/Length 16>>\nstream\n0 0 m 100 0 l S\nendstream",
        6: b"<< /Type /OCG /Name (Layer A)>>",
    }
    out = bytearray(b"%PDF-1.7\n")
    offsets = {}
    for number in sorted(objects):
        offsets[number] = len(out)
        out += f"{number} 0 obj\n".encode() + objects[number] + b"\nendobj\n"
    xref = len(out)
    out += b"xref\n0 7\n0000000000 65535 f \n"
    for number in range(1, 7):
        out += f"{offsets[number]:010d} 00000 n \n".encode()
    out += (
        b"trailer\n<< /Size 7 /Root 1 0 R >>\nstartxref\n"
        + str(xref).encode()
        + b"\n%%EOF\n"
    )

    page = read_page_geometry(bytes(out))
    names = [name for name, _geometry in page.layers]
    assert names == ["Layer A"]


def test_cropbox_resizes_and_clips_the_page():
    data = _raw_pdf(
        b"10 10 m 190 190 l S",
        mediabox=(0, 0, 200, 200),
        page_extra=b"/CropBox [50 50 150 150] ",
    )
    page = read_page_geometry(data)
    assert page.width_pt == 100
    assert page.height_pt == 100
    commands = page.layers[0][1].to_dict()["commands"]
    assert commands[0][1] == pytest.approx(0)
    assert commands[1][2] == pytest.approx(100)


def test_page_rotation_is_applied():
    data = _raw_pdf(
        b"10 50 m 20 50 l S",
        mediabox=(0, 0, 200, 100),
        page_extra=b"/Rotate 90 ",
    )
    page = read_page_geometry(data)
    assert (page.width_pt, page.height_pt) == (100, 200)
    commands = page.layers[0][1].to_dict()["commands"]
    y_values = [command[2] for command in commands]
    assert y_values[0] != y_values[1]


def test_media_box_origin_moves_content_to_the_displayed_page():
    data = _raw_pdf(b"110 110 m 190 190 l S", mediabox=(100, 100, 300, 300))
    page = read_page_geometry(data)
    assert page.width_pt == 200
    assert page.layers[0][1].to_dict()["commands"][0][1] == pytest.approx(10)


def test_missing_media_box_falls_back_to_letter_with_an_issue():
    data = _raw_pdf(
        b"10 10 m 190 190 l S",
        page_extra=b"/MediaBox null ",
    )
    page = read_page_geometry(data)
    assert page.width_pt == 612
    assert page.height_pt == 792
    assert [issue.code for issue in page.issues] == ["page_box_defaulted"]


def test_titles_decode_through_the_pdf_encodings():
    cases = [
        (b"<FEFF0043007500742013002000AC00300033>", "Cut– ¬03"),
        (b"<FFFE4300750074002000310030002000AC003000>", "Cut 10 ¬0"),
        (b"<EFBBBF437574E2809320E282AC2033>", "Cut– € 3"),
        (b"(Cut\\205Engrave \\240 3)", "Cut–Engrave € 3"),
    ]
    for encoded, expected in cases:
        data = _raw_pdf(
            b"10 10 m 190 190 l S",
            info=b"<< /Title " + encoded + b" >>",
        )
        assert read_info(data).title == expected, encoded


def test_issues_are_structured():
    def draw(context):
        context.set_line_cap(cairo.LINE_CAP_ROUND)
        context.set_dash([0, 6])
        context.move_to(10, 50)
        context.line_to(90, 50)
        context.stroke()

    page = read_page_geometry(_pdf(draw))
    issue = page.issues[0]
    assert issue.code == "dotted_lines"
    assert issue.detail is None
    assert issue.message
    assert "dotted_lines" in repr(issue)


def _pdf_with_objects(objects):
    out = bytearray(b"%PDF-1.7\n")
    offsets = {}
    for number in sorted(objects):
        offsets[number] = len(out)
        out += f"{number} 0 obj\n".encode() + objects[number] + b"\nendobj\n"
    xref = len(out)
    largest = max(offsets) + 1
    out += f"xref\n0 {largest}\n".encode() + b"0000000000 65535 f \n"
    for number in range(1, largest):
        if number in offsets:
            out += f"{offsets[number]:010d} 00000 n \n".encode()
        else:
            out += b"0000000000 65535 f \n"
    out += (
        b"trailer\n<< /Size "
        + str(largest).encode()
        + b" /Root 1 0 R >>\nstartxref\n"
        + str(xref).encode()
        + b"\n%%EOF\n"
    )
    return bytes(out)


def _stream(body):
    return (
        b"<< /Length "
        + str(len(body)).encode()
        + b" >>\nstream\n"
        + body
        + b"\nendstream"
    )


def test_type3_font_outlines_and_empty_glyphs_are_extracted():
    widths = [300] + [0] * 32 + [600]
    widths_bytes = b" ".join(str(w).encode() for w in widths)
    data = _pdf_with_objects(
        {
            1: b"<< /Type /Catalog /Pages 2 0 R >>",
            2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100]"
            b" /Resources << /Font << /F3 5 0 R >> >> /Contents 4 0 R >>",
            4: _stream(b"BT /F3 20 Tf 10 50 Td (A A) Tj ET"),
            5: b"<< /Type /Font /Subtype /Type3"
            b" /FontBBox [0 0 600 700]"
            b" /FontMatrix [0.001 0 0 0.001 0 0]"
            b" /CharProcs << /A 6 0 R /space 7 0 R >>"
            b" /Encoding << /Type /Encoding /Differences [32 /space 65 /A] >>"
            b" /FirstChar 32 /LastChar 65"
            b" /Widths [" + widths_bytes + b"] >>",
            6: _stream(b"600 0 d0 0 0 500 700 re f"),
            7: _stream(b"300 0 0 0 0 0 d1"),
        }
    )

    page = read_page_geometry(data)

    assert page.issues == []
    _name, geometry = page.layers[0]
    assert geometry.rect() == pytest.approx((10, 50, 38, 64))


def test_type3_font_recursion_is_bounded():
    data = _pdf_with_objects(
        {
            1: b"<< /Type /Catalog /Pages 2 0 R >>",
            2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100]"
            b" /Resources << /Font << /F3 5 0 R >> >> /Contents 4 0 R >>",
            4: _stream(b"BT /F3 20 Tf 10 50 Td (A) Tj ET"),
            5: b"<< /Type /Font /Subtype /Type3"
            b" /FontBBox [0 0 600 700]"
            b" /FontMatrix [0.001 0 0 0.001 0 0]"
            b" /CharProcs << /A 6 0 R >>"
            b" /Encoding << /Type /Encoding /Differences [65 /A] >>"
            b" /FirstChar 65 /LastChar 65 /Widths [600] >>",
            6: _stream(b"600 0 d0 BT /F3 1 Tf (A) Tj ET"),
        }
    )

    page = read_page_geometry(data)

    assert any(issue.code == "page_too_complex" for issue in page.issues)


def test_glyph_name_lookup_resolves_adobe_glyph_list():
    data = _pdf_with_objects(
        {
            1: b"<< /Type /Catalog /Pages 2 0 R >>",
            2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            3: b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 200 100]"
            b" /Resources << /Font << /F1 5 0 R >> >> /Contents 4 0 R >>",
            4: _stream(b"BT /F1 20 Tf 10 50 Td (A A) Tj ET"),
            5: b"<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica"
            b" /Encoding << /Type /Encoding /Differences"
            b" [32 /space 65 /hyphen] >> >>",
        }
    )

    page = read_page_geometry(data)

    assert [issue.code for issue in page.issues] == ["font_not_embedded"]
    _name, geometry = page.layers[0]
    assert not geometry.is_empty()
    x0, _y0, x1, _y1 = geometry.rect()
    assert x1 - x0 > 12


class TestFormTree:
    """``read_page_geometry_with_forms`` keeps where forms are placed."""

    def test_flat_result_matches_read_page_geometry(self):
        data = (ASSETS / "form.pdf").read_bytes()

        read = read_page_geometry_with_forms(data)
        flat = read_page_geometry(data)

        assert [(name, geo.rect()) for name, geo in read.output.layers] == [
            (name, geo.rect()) for name, geo in flat.layers
        ]
        assert read.output.width_pt == flat.width_pt
        assert read.output.height_pt == flat.height_pt

    def test_page_without_forms_has_none(self):
        def draw(context):
            context.move_to(10, 10)
            context.line_to(90, 90)
            context.stroke()

        read = read_page_geometry_with_forms(_pdf(draw))

        assert read.forms == []
        assert [geo.rect() for _, geo in read.own_layers] == [
            geo.rect() for _, geo in read.output.layers
        ]

    def test_nested_forms_keep_their_nesting(self):
        data = (ASSETS / "form.pdf").read_bytes()

        outer = read_page_geometry_with_forms(data).forms[0]

        assert outer.name == "fzFrm0"
        assert outer.layers == []
        assert [child.name for child in outer.children] == ["fullpage"]
        assert outer.children[0].children == []

    def test_form_transform_is_composed_with_its_parent(self):
        data = (ASSETS / "form.pdf").read_bytes()

        child = read_page_geometry_with_forms(data).forms[0].children[0]

        assert child.transform.get_translation() == pytest.approx((20.0, 20.0))

    def test_form_holds_its_own_geometry_in_page_coordinates(self):
        data = (ASSETS / "form.pdf").read_bytes()

        child = read_page_geometry_with_forms(data).forms[0].children[0]

        assert [name for name, _ in child.layers] == [None]
        assert child.layers[0][1].rect() == pytest.approx((30, 30, 110, 110))

    def test_own_layers_hold_only_the_content_outside_forms(self):
        data = formbuild_helper.pdf(
            {
                **formbuild_helper.page(
                    resources=b"<< /XObject << /Fm0 5 0 R >> >>",
                    contents=b"0 0 m 10 10 l S /Fm0 Do",
                ),
                5: formbuild_helper.form(
                    b"50 50 m 60 60 l S", matrix=b"[1 0 0 1 20 20]"
                ),
            }
        )

        read = read_page_geometry_with_forms(data)

        assert [geo.rect() for _, geo in read.own_layers] == [
            (0.0, 0.0, 10.0, 10.0)
        ]
        assert read.forms[0].layers[0][1].rect() == pytest.approx(
            (70.0, 70.0, 80.0, 80.0)
        )

    def test_content_outside_forms_and_forms_are_reported_together(self):
        data = formbuild_helper.pdf(
            {
                **formbuild_helper.page(
                    resources=b"<< /XObject << /Fm0 5 0 R >> >>",
                    contents=b"0 0 m 10 10 l S /Fm0 Do",
                ),
                5: formbuild_helper.form(b"50 50 m 60 60 l S"),
            }
        )

        read = read_page_geometry_with_forms(data)

        total = [(None, read.own_layers[0][1])]
        total += read.forms[0].layers
        flat = dict(read.output.layers)[None]
        merged = Geometry()
        for _, geometry in total:
            merged.extend(geometry)
        assert merged.rect() == pytest.approx(flat.rect())

    def test_recursive_form_is_reported_without_content(self):
        data = formbuild_helper.pdf(
            {
                **formbuild_helper.page(
                    resources=b"<< /XObject << /Fm0 5 0 R >> >>",
                    contents=b"/Fm0 Do",
                ),
                5: formbuild_helper.form(
                    b"/Fm0 Do", resources=b"<< /XObject << /Fm0 5 0 R >> >>"
                ),
            }
        )

        read = read_page_geometry_with_forms(data)

        assert [node.name for node in read.forms] == ["Fm0"]
        assert read.forms[0].layers == []
        [inner] = read.forms[0].children
        assert inner.layers == []
        assert "form_recursion" in [i.code for i in read.output.issues]

    def test_form_in_a_layer_keeps_its_layer(self):
        data = formbuild_helper.pdf(
            {
                **formbuild_helper.page(
                    resources=b"<< /XObject << /Fm0 5 0 R >> >>",
                    contents=b"/Fm0 Do",
                ),
                5: formbuild_helper.form(b"50 50 m 60 60 l S", oc=b"9 0 R"),
                9: b"<< /Type /OCG /Name (Layer A) >>",
            }
        )

        read = read_page_geometry_with_forms(data)

        assert [name for name, _ in read.forms[0].layers] == ["Layer A"]
        assert [name for name, _ in read.output.layers] == ["Layer A"]

    def test_a_form_that_draws_and_places_forms_is_kept_nested(self):
        data = (ASSETS / "nested-forms.pdf").read_bytes()

        [outer] = read_page_geometry_with_forms(data).forms

        assert outer.name == "Fm0"
        assert [geo.rect() for _, geo in outer.layers] == [
            (20.0, 20.0, 140.0, 140.0)
        ]
        assert [child.name for child in outer.children] == ["In1", "In2"]
        assert [geo.rect() for _, geo in outer.children[0].layers] == [
            (30.0, 30.0, 60.0, 60.0)
        ]
        assert [geo.rect() for _, geo in outer.children[1].layers] == [
            (105.0, 105.0, 120.0, 120.0)
        ]
