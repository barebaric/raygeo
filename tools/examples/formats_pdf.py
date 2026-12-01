"""Generate PDF path extraction example images."""

import matplotlib.pyplot as plt

from raygeo.formats.pdf import read_page_geometry
from tools.plot import plot_geometry

CONTENT = """q
0 0 0 RG
2 w
10 10 m
90 10 l
90 90 l
10 90 l
h
S
Q
q
0 0 0 RG
[10 5] 0 d
10 50 m
90 50 l
S
Q
BT
/F1 18 Tf
10 70 Td
(Hello PDF)Tj
ET
"""


def _minimal_pdf(content: str) -> bytes:
    """Wrap a content stream in a one-page PDF with a correct xref."""
    stream = content.encode("ascii")
    objects = [
        b"<< /Type /Catalog /Pages 2 0 R >>",
        b"<< /Type /Pages /Count 1 /Kids [3 0 R] >>",
        (
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 100 100] "
            b"/Resources << /Font << /F1 << /Type /Font /Subtype /Type1 "
            b"/BaseFont /Helvetica /Encoding /WinAnsiEncoding >> >> >> "
            b"/Contents 4 0 R >>"
        ),
        (
            b"<< /Length "
            + str(len(stream)).encode("ascii")
            + b" >>\nstream\n"
            + stream
            + b"endstream"
        ),
    ]

    output = bytearray(b"%PDF-1.4\n")
    offsets = [0]
    for number, body in enumerate(objects, start=1):
        offsets.append(len(output))
        output += f"{number} 0 obj\n".encode("ascii")
        output += body
        output += b"\nendobj\n"

    xref_offset = len(output)
    output += f"xref\n0 {len(objects) + 1}\n".encode("ascii")
    output += b"0000000000 65535 f \n"
    for offset in offsets[1:]:
        output += f"{offset:010d} 00000 n \n".encode("ascii")
    output += (
        f"trailer\n<< /Size {len(objects) + 1} /Root 1 0 R >>\n"
        f"startxref\n{xref_offset}\n%%EOF\n"
    ).encode("ascii")
    return bytes(output)


def generate_reading():
    """Read a page with a rectangle and a dashed line."""
    page = read_page_geometry(_minimal_pdf(CONTENT))
    geometry = page.layers[0][1]

    fig, ax = plt.subplots(figsize=(5, 5))
    plot_geometry(ax, geometry, color="black", label="Painted paths")
    ax.set_xlim(0, page.width_pt)
    ax.set_ylim(0, page.height_pt)
    ax.set_aspect("equal")
    ax.grid(True, alpha=0.3)
    ax.set_title("PDF page paths")
    ax.legend()
    fig.tight_layout()
    return fig


__docs_target__ = ["raygeo.formats.pdf.md"]
__images__ = [
    {
        "heading": None,
        "caption": "A rectangle and a dashed line extracted from a PDF page",
        "function": generate_reading,
    },
]
