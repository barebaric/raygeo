"""Shared helpers for the DXF tests."""

from pathlib import Path

ASSETS = Path(__file__).parent / "assets"


def asset(name: str) -> str:
    """The text of a DXF asset file."""
    return (ASSETS / name).read_text()


def document(entities, header=None, styles=None) -> str:
    """Wrap entity definitions in a minimal DXF document.

    Each entity is a ``(type, layer, [(group_code, value), ...])`` tuple.
    ``styles`` is a list of :func:`style` entries for the ``STYLE`` table.
    """
    lines = ["0", "SECTION", "2", "HEADER"]
    for name, value in (header or {}).items():
        lines += ["9", name, str(value_code(value)), str(value)]
    lines += ["0", "ENDSEC"]
    if styles:
        lines += table_lines("STYLE", styles)
    lines += ["0", "SECTION", "2", "ENTITIES"]
    lines += entity_lines(entities)
    lines += ["0", "ENDSEC", "0", "EOF"]
    return "\n".join(lines) + "\n"


def table_lines(name, entries) -> list[str]:
    """A ``TABLES`` section holding one table of name/value entries."""
    lines = ["0", "SECTION", "2", "TABLES"]
    lines += ["0", "TABLE", "2", name, "70", str(len(entries))]
    for entry in entries:
        lines += ["0", name]
        for code, value in entry:
            lines += [str(code), str(value)]
    lines += ["0", "ENDTAB", "0", "ENDSEC"]
    return lines


def block_document(blocks, entities) -> str:
    """Wrap block definitions and modelspace entities in a document.

    Each block is ``(name, base, contents)``, where ``base`` is an
    ``(x, y)`` pair and ``contents`` is a list of entities in the same
    form :func:`document` takes.
    """
    lines = ["0", "SECTION", "2", "BLOCKS"]
    for name, (x, y), contents in blocks:
        lines += ["0", "BLOCK", "8", "0", "2", name]
        lines += ["10", str(x), "20", str(y), "30", "0"]
        lines += entity_lines(contents)
        lines += ["0", "ENDBLK"]
    lines += ["0", "ENDSEC", "0", "SECTION", "2", "ENTITIES"]
    lines += entity_lines(entities)
    lines += ["0", "ENDSEC", "0", "EOF"]
    return "\n".join(lines) + "\n"


def entity_lines(entities) -> list[str]:
    """The group-code lines of a list of entity tuples."""
    lines: list[str] = []
    for kind, layer, values in entities:
        lines += ["0", kind, "8", layer]
        for code, value in values:
            lines += [str(code), str(value)]
    return lines


def value_code(value) -> int:
    """The group code a header value needs: 70 for ints, 1 for strings."""
    return 70 if isinstance(value, int) else 1


def line(x1, y1, x2, y2, layer="0", z1=0.0, z2=0.0):
    """A LINE entity."""
    return (
        "LINE",
        layer,
        [
            (10, x1),
            (20, y1),
            (30, z1),
            (11, x2),
            (21, y2),
            (31, z2),
        ],
    )


def insert(block, x, y, layer="0", rotation=0.0, x_scale=1.0, y_scale=1.0):
    """An INSERT entity."""
    return (
        "INSERT",
        layer,
        [
            (2, block),
            (10, x),
            (20, y),
            (30, 0.0),
            (41, x_scale),
            (42, y_scale),
            (43, 1.0),
            (50, rotation),
        ],
    )


def arc(cx, cy, radius, start_deg, end_deg, layer="0"):
    """An ARC entity, counter-clockwise from start to end."""
    return (
        "ARC",
        layer,
        [
            (10, cx),
            (20, cy),
            (30, 0.0),
            (40, radius),
            (50, start_deg),
            (51, end_deg),
        ],
    )


def circle(cx, cy, radius, layer="0"):
    """A CIRCLE entity."""
    return (
        "CIRCLE",
        layer,
        [(10, cx), (20, cy), (30, 0.0), (40, radius)],
    )


def rectangle(x, y, w, h, layer="0"):
    """A closed LWPOLYLINE rectangle."""
    return (
        "LWPOLYLINE",
        layer,
        [
            (90, 4),
            (70, 1),
            (10, x),
            (20, y),
            (10, x + w),
            (20, y),
            (10, x + w),
            (20, y + h),
            (10, x),
            (20, y + h),
        ],
    )


def style(
    name="STANDARD",
    font="arial.ttf",
    height=0.0,
    width=1.0,
    oblique=0.0,
):
    """A STYLE table entry."""
    return [
        (2, name),
        (70, 0),
        (40, height),
        (41, width),
        (50, oblique),
        (3, font),
    ]


def text(
    x,
    y,
    value,
    height=10.0,
    rotation=0.0,
    layer="0",
    style_name="STANDARD",
    width=1.0,
    h_align=0,
    v_align=0,
):
    """A TEXT entity."""
    return (
        "TEXT",
        layer,
        [
            (10, x),
            (20, y),
            (30, 0.0),
            (40, height),
            (1, value),
            (50, rotation),
            (41, width),
            (7, style_name),
            (72, h_align),
            (73, v_align),
        ],
    )


def mtext(
    x,
    y,
    value,
    height=10.0,
    rotation=0.0,
    layer="0",
    style_name="STANDARD",
    attachment=1,
):
    """An MTEXT entity."""
    return (
        "MTEXT",
        layer,
        [
            (10, x),
            (20, y),
            (30, 0.0),
            (40, height),
            (1, value),
            (50, rotation),
            (7, style_name),
            (71, attachment),
        ],
    )


def types(geometry) -> list[str]:
    """The command class names of a geometry."""
    return [type(command).__name__ for command in geometry.data]


def ends(geometry, digits: int = 6) -> list[tuple]:
    """The rounded end points of a geometry's commands."""
    return [
        tuple(round(value, digits) for value in command.end)
        for command in geometry.data
    ]
