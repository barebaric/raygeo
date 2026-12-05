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
    """Show the nested forms of a page, each where it is placed."""
    read = read_page_geometry_with_forms((ASSETS / "form.pdf").read_bytes())

    fig, ax = plt.subplots(figsize=(6, 4))
    ax.set_xlim(0, read.output.width_pt)
    ax.set_ylim(0, read.output.height_pt)
    ax.set_aspect("equal")
    ax.grid(True, alpha=0.3)
    ax.set_title("Nested form XObjects kept apart")

    def draw(node, depth):
        color = ["#1f77b4", "#d62728", "#2ca02c"][depth % 3]
        own = Geometry()
        for _, geometry in node.layers:
            own.extend(geometry)
        if not own.is_empty():
            plot_geometry(ax, own, color=color, linewidth=2.5)
            ax.plot([], [], color=color, linewidth=2.5, label=node.name)
        for child in node.children:
            draw(child, depth + 1)

    for node in read.forms:
        draw(node, 0)
    ax.legend(loc="lower left")
    fig.tight_layout()
    return fig


__docs_target__ = ["raygeo.formats.pdf.content.md"]
__images__ = [
    {
        "heading": "read_page_geometry_with_forms",
        "caption": "Nested forms, each kept where the page places it",
        "function": generate_form_tree,
    },
]
