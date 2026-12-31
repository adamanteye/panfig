"""extract widths and compact glyph outlines, without compiling the pscat interpreter."""

import hashlib
import io
import sys
import tarfile
import zlib
from pathlib import Path
from urllib.request import urlopen

from fontTools.pens.svgPathPen import SVGPathPen
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parents[1]
CACHE = ROOT / "target" / "eps-fonts"
ARCHIVE = "pscat-0.8.0"
SHA256 = "5e6c263d40822daecf2d514506756bf88a538b28b93a010feb9ff8144fb86cfc"


def archive():
    # the same release supplies the OFL notices and the original font assets.
    path = CACHE / (ARCHIVE + ".crate")
    if not path.exists() or hashlib.sha256(path.read_bytes()).hexdigest() != SHA256:
        with urlopen("https://static.crates.io/crates/pscat/" + path.name, timeout=120) as response:
            data = response.read()
        if hashlib.sha256(data).hexdigest() != SHA256:
            raise ValueError("font archive checksum mismatch")
        path.write_bytes(data)
    return tarfile.open(path)


def face(data):
    font = TTFont(io.BytesIO(data))
    glyphs = font.getGlyphSet()
    cmap = font.getBestCmap()
    widths, paths = [], []
    for code in range(256):
        name = cmap.get(code, ".notdef")
        pen = SVGPathPen(glyphs, ntos=lambda x: str(round(x, 2)).removesuffix(".0"))
        if name != ".notdef":
            glyphs[name].draw(pen)
        widths.append(font["hmtx"][name][0])
        paths.append(pen.getCommands())
    return font["head"].unitsPerEm, widths, zlib.compress("\n".join(paths).encode(), 9)


def build(destination):
    CACHE.mkdir(parents=True, exist_ok=True)
    faces = [f"Liberation{family}-{style}.ttf"
             for family in ("Sans", "Serif", "Mono")
             for style in ("Regular", "Bold", "Italic", "BoldItalic")]
    faces += ["base35/URW-symbols/StandardSymbolsPS.otf", "base35/URW-symbols/D050000L.otf"]
    rows = []
    with archive() as package:
        def read(name):
            return package.extractfile(ARCHIVE + "/fonts/" + name).read()

        if destination == "--notices":
            notices = [f"Glyph outlines and advance widths extracted from {ARCHIVE} font assets.",
                       "https://github.com/PSCatLabs/pscat", *faces]
            for name in ("LICENSE", "base35/URW-symbols/LICENSE.md", "base35/URW-symbols/LICENSE.OFL"):
                notices.append(read(name).decode())
            (ROOT / "pscat.LICENSE").write_text("\n\n".join(notices))
            return

        out = Path(destination)
        for index, name in enumerate(faces):
            units, widths, paths = face(read(name))
            (out / f"{index}.z").write_bytes(paths)
            rows.append(f'({units}, {widths}, include_bytes!("{index}.z")),')
        (out / "faces.rs").write_text("&[\n" + "\n".join(rows) + "\n]")


if __name__ == "__main__":
    build(sys.argv[1])
