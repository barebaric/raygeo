"""Generate PDF form XObject example images."""

from pathlib import Path

import matplotlib.pyplot as plt

from raygeo.formats.pdf.content import read_page_geometry_with_forms
from raygeo.geo import Geometry
from tools.plot import plot_geometry

ASSETS = (
    Path(__file__).resolve().parents[2]
    / "tests"
    / "formats"
    / "pdf"
    / "assets"
)


def generate_form_tree():
    """Show a form that draws, and the forms it places, kept apart.

    Each top-level form is a unit. A form that places other forms keeps
    the nesting: the outer one draws the frame, and the two forms it
    places draw inside it.
    """
    read = read_page_geometry_with_forms(
        (ASSETS / "nested-forms.pdf").read_bytes()
    )

    fig, ax = plt.subplots(figsize=(6, 4.6))
    ax.set_xlim(0, read.output.width_pt)
    ax.set_ylim(0, read.output.height_pt)
    ax.set_aspect("equal")
    ax.grid(True, alpha=0.3)
    ax.set_title("Forms that draw, and the forms they place")

    colors = ["#1f77b4", "#d62728", "#2ca02c"]

    def draw(node, depth):
        color = colors[depth % len(colors)]
        own = Geometry()
        for _, geometry in node.layers:
            own.extend(geometry)
        if not own.is_empty():
            plot_geometry(ax, own, color=color, linewidth=2.5)
            label = node.name if depth == 0 else f"{node.name} (in {depth})"
            ax.plot([], [], color=color, linewidth=2.5, label=label)
        for child in node.children:
            draw(child, depth + 1)

    for node in read.forms:
        draw(node, 0)
    ax.legend(loc="upper center", bbox_to_anchor=(0.5, -0.08), ncol=3)
    fig.tight_layout()
    return fig


__docs_target__ = ["raygeo.formats.pdf.content.md"]
__images__ = [
    {
        "heading": "read_page_geometry_with_forms",
        "caption": "A form that draws a frame and places two drawn forms",
        "function": generate_form_tree,
    },
]
