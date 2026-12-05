"""Generate DXF block insertion example images."""

import matplotlib.pyplot as plt

from raygeo.formats.dxf.reader import read_with_insert_tree
from tools.plot import plot_geometry

DEPTH_COLORS = ["steelblue", "tomato"]


def _entity_lines(entities):
    """The group-code lines of ``(type, layer, [(code, value)])`` tuples."""
    lines = []
    for kind, layer, values in entities:
        lines += ["0", kind, "8", layer]
        for code, value in values:
            lines += [str(code), str(value)]
    return lines


def _block_document(blocks, entities):
    """Wrap block definitions and modelspace entities in an R12 DXF."""
    lines = ["0", "SECTION", "2", "BLOCKS"]
    for name, contents in blocks:
        lines += ["0", "BLOCK", "2", name, "10", "0", "20", "0", "30", "0"]
        lines += _entity_lines(contents)
        lines += ["0", "ENDBLK"]
    lines += ["0", "ENDSEC", "0", "SECTION", "2", "ENTITIES"]
    lines += _entity_lines(entities)
    lines += ["0", "ENDSEC", "0", "EOF"]
    return "\n".join(lines) + "\n"


def _insert(block, x, y):
    return ("INSERT", "0", [(2, block), (10, x), (20, y), (30, 0)])


def _circle(x, y, radius):
    return ("CIRCLE", "0", [(10, x), (20, y), (30, 0), (40, radius)])


def _plate(width, height):
    corners = [(0, 0), (width, 0), (width, height), (0, height)]
    return [
        (
            "LINE",
            "0",
            [
                (10, start[0]),
                (20, start[1]),
                (30, 0),
                (11, end[0]),
                (21, end[1]),
                (31, 0),
            ],
        )
        for start, end in zip(corners, corners[1:] + corners[:1])
    ]


def generate_insert_tree():
    """A plate that places two screws, read as a tree of insertions."""
    document = _block_document(
        [
            (
                "PLATE",
                _plate(60, 30)
                + [_insert("SCREW", 10, 15), _insert("SCREW", 50, 15)],
            ),
            ("SCREW", [_circle(0, 0, 4), _circle(0, 0, 1.5)]),
        ],
        [_insert("PLATE", 0, 0)],
    )
    tree = read_with_insert_tree(document)

    fig, ax = plt.subplots(figsize=(9, 5.5))

    def draw(node, depth):
        color = DEPTH_COLORS[depth % len(DEPTH_COLORS)]
        for _, geometry in node.layers:
            plot_geometry(ax, geometry, color=color, linewidth=2.5)
        for child in node.children:
            draw(child, depth + 1)

    for node in tree.inserts:
        draw(node, 0)
    ax.plot([], [], color=DEPTH_COLORS[0], label="PLATE, drawn by itself")
    ax.plot([], [], color=DEPTH_COLORS[1], label="SCREW, inserted by PLATE")

    ax.set_xlim(-3, 63)
    ax.set_ylim(-6, 36)
    ax.set_aspect("equal")
    ax.grid(True, alpha=0.3)
    ax.legend(loc="lower left")
    ax.set_title("A block that places another block, read as a tree")
    fig.tight_layout()
    return fig


__docs_target__ = ["raygeo.formats.dxf.reader.md"]
__images__ = [
    {
        "heading": "read_with_insert_tree",
        "caption": (
            "A plate that places two screws: nested insertions kept apart"
        ),
        "function": generate_insert_tree,
    },
]
