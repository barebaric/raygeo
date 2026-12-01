"""Generate PDF text extraction example images."""

from pathlib import Path

import matplotlib.pyplot as plt

from raygeo.formats.pdf import read_page_geometry
from tools.plot import plot_geometry

ASSET = (
    Path(__file__).resolve().parents[2]
    / "tests"
    / "formats"
    / "pdf"
    / "assets"
    / "text-type0.pdf"
)


def generate_reading():
    """Plot the glyph outlines of the Type0 text fixture."""
    page = read_page_geometry(ASSET.read_bytes())
    geometry = page.layers[0][1]
    x0, y0, x1, y1 = geometry.rect()

    fig, ax = plt.subplots(figsize=(6, 3))
    plot_geometry(ax, geometry, color="black")
    ax.set_xlim(x0 - 5, x1 + 5)
    ax.set_ylim(y0 - 5, y1 + 5)
    ax.set_aspect("equal")
    ax.grid(True, alpha=0.3)
    ax.set_title("Text outlines from a PDF page")
    fig.tight_layout()
    return fig


__docs_target__ = ["raygeo.formats.pdf.md"]
__images__ = [
    {
        "heading": None,
        "caption": "Text from text-type0.pdf, extracted as glyph outlines",
        "function": generate_reading,
    },
]
