#!/usr/bin/env python3
"""Generate the app icon assets in assets/ (requires Pillow).

    python3 tools/make_icons.py assets

Writes weather.ico (Windows), Weather.icns (macOS), icon.png and the raw
64x64 RGBA window icon used by the GUI.
"""
import io, struct, sys, math
from PIL import Image, ImageDraw, ImageFilter
out = sys.argv[1]
S = 1024
im = Image.new("RGBA", (S, S), (0, 0, 0, 0))
d = ImageDraw.Draw(im)
# Sun: rays, then radial gradient disc
cx, cy, r = S*0.40, S*0.38, S*0.20
for i in range(12):
    a = i / 12 * 2 * math.pi
    base = (cx + math.cos(a)*r*1.15, cy + math.sin(a)*r*1.15)
    tip = (cx + math.cos(a)*r*1.70, cy + math.sin(a)*r*1.70)
    n = (math.cos(a+math.pi/2)*r*0.18, math.sin(a+math.pi/2)*r*0.18)
    d.polygon([(base[0]+n[0], base[1]+n[1]), tip, (base[0]-n[0], base[1]-n[1])], fill=(255,176,32,255), outline=(224,123,0,255))
d.ellipse([cx-r*1.04, cy-r*1.04, cx+r*1.04, cy+r*1.04], fill=(232,138,0,255))
for k in range(60):
    t = k/59
    rr = r*(1-t*0.85)
    ox, oy = -0.18*r*t, -0.22*r*t
    c = tuple(int(a+(b-a)*t) for a,b in zip((255,154,0),(255,242,122)))
    d.ellipse([cx+ox-rr, cy+oy-rr, cx+ox+rr, cy+oy+rr], fill=c+(255,))
# Cloud
def cloud(img, cx, cy, s, base, top, edge):
    dd = ImageDraw.Draw(img)
    blobs = [(-0.42,0.10,0.30),(-0.08,-0.12,0.40),(0.32,0.02,0.32),(0.05,0.18,0.30)]
    def shape(col, grow=0, dy=0, scale=1.0, offs=(0,0), only=None):
        for j,(ox,oy,rr) in enumerate(blobs if only is None else blobs[:only]):
            R = rr*s*scale+grow
            x, y = cx+ox*s+offs[0]*s, cy+oy*s+dy+offs[1]*s
            dd.ellipse([x-R, y-R, x+R, y+R], fill=col)
    shape(edge, grow=8, dy=0.03*s)
    dd.rounded_rectangle([cx-0.62*s-8, cy+0.05*s-8+0.03*s, cx+0.62*s+8, cy+0.42*s+8+0.03*s], radius=0.2*s, fill=edge)
    shape(base)
    dd.rounded_rectangle([cx-0.62*s, cy+0.05*s, cx+0.62*s, cy+0.42*s], radius=0.18*s, fill=base)
    shape(tuple(int(a+(b-a)*0.75) for a,b in zip(base[:3], top[:3]))+(255,), scale=0.86, offs=(-0.02,-0.06))
    shape(top, scale=0.55, offs=(-0.05,-0.10), only=3)
# soft drop shadow
sh = Image.new("RGBA", (S, S), (0,0,0,0))
cloud(sh, S*0.56, S*0.60, S*0.62, (0,0,0,110), (0,0,0,110), (0,0,0,110))
sh = sh.filter(ImageFilter.GaussianBlur(S*0.02))
im = Image.alpha_composite(im, Image.new("RGBA",(S,S),(0,0,0,0)))
canvas = Image.new("RGBA", (S, S), (0,0,0,0))
canvas.paste(sh, (int(S*0.015), int(S*0.03)), sh)
canvas = Image.alpha_composite(canvas, im)
cloud(canvas, S*0.56, S*0.60, S*0.62, (185,198,216,255), (255,255,255,255), (125,140,165,255))
sizes = [256, 128, 64, 48, 32, 24, 16]
canvas.resize((256,256), Image.LANCZOS).save(out + "/weather.ico", sizes=[(s,s) for s in sizes])
canvas.resize((256,256), Image.LANCZOS).save(out + "/icon.png")
open(out + "/icon-64.rgba", "wb").write(canvas.resize((64,64), Image.LANCZOS).tobytes())

# macOS .icns: artwork inset on Apple's 1024 grid (824 px content), PNG entries.
mac = Image.new("RGBA", (S, S), (0, 0, 0, 0))
mac.alpha_composite(canvas.resize((824, 824), Image.LANCZOS), (100, 100))
entries = [(b"icp4", 16), (b"icp5", 32), (b"icp6", 64), (b"ic07", 128), (b"ic08", 256),
           (b"ic09", 512), (b"ic10", 1024), (b"ic11", 32), (b"ic12", 64), (b"ic13", 256), (b"ic14", 512)]
chunks = b""
for tag, px in entries:
    buf = io.BytesIO()
    mac.resize((px, px), Image.LANCZOS).save(buf, "PNG", optimize=True)
    data = buf.getvalue()
    chunks += tag + struct.pack(">I", len(data) + 8) + data
open(out + "/Weather.icns", "wb").write(b"icns" + struct.pack(">I", len(chunks) + 8) + chunks)
