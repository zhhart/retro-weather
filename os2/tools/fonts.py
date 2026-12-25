"""Writes src/fonts.c: the letters the program draws with, as 16 shades.

Liberation Sans (SIL Open Font License 1.1) and DejaVu Sans (Bitstream Vera
license), as installed by Ubuntu's fonts-liberation and fonts-dejavu-core."""
import os
from PIL import Image, ImageDraw, ImageFont

LIB = "/usr/share/fonts/truetype/liberation/LiberationSans-%s.ttf"
DEJA = "/usr/share/fonts/truetype/dejavu/DejaVuSans%s.ttf"
ALL = list(range(0x20, 0x7F)) + list(range(0xA0, 0x180)) + [
    0x2013, 0x2014, 0x2018, 0x2019, 0x201C, 0x201D, 0x2022, 0x2026]
BIG = [ord(c) for c in "0123456789-\u00b0"]
# In the order of the F_ names in canvas.h, for each of the two families.
FONTS = [
    (LIB % "Regular", 11, ALL), (LIB % "Regular", 13, ALL), (LIB % "Bold", 13, ALL),
    (LIB % "Bold", 16, ALL), (LIB % "Bold", 22, ALL), (LIB % "Bold", 52, BIG),
    (DEJA % "", 10, ALL), (DEJA % "", 12, ALL), (DEJA % "-Bold", 12, ALL),
    (DEJA % "-Bold", 14, ALL), (DEJA % "-Bold", 19, ALL), (DEJA % "-Bold", 46, BIG),
]

here = os.path.dirname(os.path.abspath(__file__))
data, out = bytearray(), []
for n, (path, size, letters) in enumerate(FONTS):
    font = ImageFont.truetype(path, size)
    ascent, descent = font.getmetrics()
    glyphs = []
    for code in letters:
        ch = chr(code)
        x0, y0, x1, y1 = font.getbbox(ch)
        w, h = max(x1 - x0, 0), max(y1 - y0, 0)
        start = len(data)
        if w and h:
            im = Image.new("L", (w, h), 0)
            ImageDraw.Draw(im).text((-x0, -y0), ch, font=font, fill=255)
            for y in range(h):
                row = [(im.getpixel((x, y)) + 8) // 17 for x in range(w)] + [0] * (w % 2)
                data.extend(row[i] << 4 | row[i + 1] for i in range(0, len(row), 2))
        glyphs.append((code, start, w, h, x0, y0, round(font.getlength(ch))))
    out.append((ascent, ascent + descent, glyphs))

with open(os.path.join(here, "..", "src", "fonts.c"), "w") as f:
    f.write("/* Written by tools/fonts.py from Liberation Sans and DejaVu Sans. */\n"
            '#include "canvas.h"\n\nstatic const unsigned char bits[] = {\n')
    for i in range(0, len(data), 24):
        f.write("".join("%d," % b for b in data[i:i + 24]) + "\n")
    f.write("};\n")
    for n, (_, _, glyphs) in enumerate(out):
        f.write("static const Glyph g%d[] = {\n" % n)
        for i in range(0, len(glyphs), 4):
            f.write("".join("{%d,%d,%d,%d,%d,%d,%d}," % g for g in glyphs[i:i + 4]) + "\n")
        f.write("};\n")
    f.write("const unsigned char *const font_bits = bits;\n")
    f.write("const Font fonts[%d] = {\n" % len(out))
    for n, (ascent, height, glyphs) in enumerate(out):
        f.write("    { %d, %d, %d, g%d },\n" % (ascent, height, len(glyphs), n))
    f.write("};\n")
print(len(data), "bytes of letters")
