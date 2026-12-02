"""A raw one-page PDF for content-stream level tests."""


def raw_pdf(content, width=100, height=100, pages=1):
    """Builds a tiny PDF with one page; `pages=0` omits the page."""
    body = bytearray(b"%PDF-1.7\n")
    offsets = {}
    objects = {
        1: b"<< /Type /Catalog /Pages 2 0 R>>",
        2: b"<< /Type /Pages /Kids ["
        + (b"3 0 R" if pages else b"")
        + b"] /Count "
        + str(pages).encode()
        + b">>",
    }
    if pages:
        objects[3] = (
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 "
            + str(width).encode()
            + b" "
            + str(height).encode()
            + b"] /Resources <<>> /Contents 4 0 R>>"
        )
        objects[4] = (
            b"<< /Length "
            + str(len(content)).encode()
            + b">>\nstream\n"
            + content
            + b"\nendstream"
        )
    out = body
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
