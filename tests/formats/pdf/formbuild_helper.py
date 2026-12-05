"""Building one-page PDFs whose content streams place form XObjects.

The shape of the files the form tree tests need: a form, the page that
paints it, and the optional-content group it may belong to.
"""


def stream(body):
    """A stream object with a text body."""
    return (
        b"<< /Length "
        + str(len(body)).encode()
        + b">>\nstream\n"
        + body
        + b"\nendstream"
    )


def pdf(objects):
    """A one-page PDF from a number-to-object map."""
    out = bytearray(b"%PDF-1.7\n")
    offsets = {}
    for number in sorted(objects):
        offsets[number] = len(out)
        out += f"{number} 0 obj\n".encode() + objects[number] + b"\nendobj\n"
    xref = len(out)
    largest = max(objects) + 1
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


def page(resources=b"<<>>", contents=b"", mediabox=(0, 0, 200, 200)):
    """The objects of a page, numbered 1 to 4."""
    return {
        1: b"<< /Type /Catalog /Pages 2 0 R >>",
        2: b"<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
        3: b"<< /Type /Page /Parent 2 0 R /MediaBox ["
        + b" ".join(str(value).encode() for value in mediabox)
        + b"] /Resources "
        + resources
        + b" /Contents 4 0 R >>",
        4: stream(contents),
    }


def form(body, matrix=b"[1 0 0 1 0 0]", resources=None, oc=None):
    """A form XObject stream object."""
    extras = b""
    if resources is not None:
        extras += b" /Resources " + resources
    if oc is not None:
        extras += b" /OC " + oc
    return (
        b"<< /Type /XObject /Subtype /Form /BBox [0 0 100 100] /Matrix "
        + matrix
        + extras
        + b" /Length "
        + str(len(body)).encode()
        + b">>\nstream\n"
        + body
        + b"\nendstream"
    )
