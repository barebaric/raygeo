"""Generate PDF reader example images."""

from pathlib import Path

import matplotlib.pyplot as plt

from raygeo.formats.pdf.content import read_page_geometry
from tools.plot import plot_geometry

ASSETS = (
    Path(__file__).resolve().parents[2]
    / "tests"
    / "formats"
    / "pdf"
    / "assets"
)


def _page(name):
    return read_page_geometry((ASSETS / name).read_bytes())


def _page_figure(page, title):
    fig, ax = plt.subplots(figsize=(6, 4))
    ax.set_xlim(0, page.width_pt)
    ax.set_ylim(0, page.height_pt)
    ax.set_aspect("equal")
    ax.grid(True, alpha=0.3)
    ax.set_title(title)
    fig.tight_layout()
    return fig, ax


def generate_paths():
    """Plot lines, a rectangle, a cubic curve and a dashed line."""
    page = _page("vector.pdf")
    fig, ax = _page_figure(page, "PDF paths and dashes")
    for geometry in page.layers[0][1:]:
        plot_geometry(ax, geometry, color="black")
    return fig


def generate_layers():
    """Plot optional-content groups in separate colours."""
    page = _page("layers.pdf")
    fig, ax = _page_figure(page, "Optional-content groups")
    colors = ["#1f77b4", "#d62728", "#2ca02c", "#9467bd"]
    for index, (name, geometry) in enumerate(page.layers):
        plot_geometry(
            ax,
            geometry,
            color=colors[index % len(colors)],
            label=name or "No layer",
        )
    ax.legend(loc="lower left")
    return fig


def generate_form():
    """Plot paths that a translated form XObject places on the page."""
    page = _page("form.pdf")
    fig, ax = _page_figure(page, "Translated form XObject")
    for geometry in page.layers[0][1:]:
        plot_geometry(ax, geometry, color="black")
    return fig


def _text_figure(name, title):
    page = _page(name)
    geometry = page.layers[0][1]
    x0, y0, x1, y1 = geometry.rect()
    fig, ax = plt.subplots(figsize=(6, 3))
    plot_geometry(ax, geometry, color="black")
    ax.set_xlim(x0 - 5, x1 + 5)
    ax.set_ylim(y0 - 5, y1 + 5)
    ax.set_aspect("equal")
    ax.grid(True, alpha=0.3)
    ax.set_title(title)
    fig.tight_layout()
    return fig


def generate_embedded_text():
    """Plot text drawn with an embedded Type0 font."""
    return _text_figure("text-type0.pdf", "Text with an embedded Type0 font")


def generate_system_text():
    """Plot Base14 text drawn with a system font substitute."""
    return _text_figure(
        "text-base14.pdf", "Text with a system font substitute"
    )


__docs_target__ = ["raygeo.formats.pdf.md"]

__images__ = [
    {
        "heading": None,
        "caption": "Lines, a rectangle, a cubic curve and a dashed line",
        "function": generate_paths,
    },
    {
        "heading": None,
        "caption": "Optional-content groups imported as separate layers",
        "function": generate_layers,
    },
    {
        "heading": None,
        "caption": "A rectangle placed through a translated form XObject",
        "function": generate_form,
    },
    {
        "heading": None,
        "caption": "Text drawn with an embedded Type0 font",
        "function": generate_embedded_text,
    },
    {
        "heading": None,
        "caption": "Base14 text drawn with a system font substitute",
        "function": generate_system_text,
    },
]
