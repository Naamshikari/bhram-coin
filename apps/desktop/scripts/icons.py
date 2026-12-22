# The app's icons from the design set: python3 scripts/icons.py <coin-1024.webp> <folder with mark-16..64.png>
# From 128 pixels up the coin itself; below that its details are lost, so the mark stands for it.
import io, sys
from pathlib import Path
from PIL import Image
coin, marks, out = Image.open(sys.argv[1]).convert("RGBA"), Path(sys.argv[2]), Path(__file__).resolve().parent.parent / "src-tauri/icons"
def at(n: int) -> Image.Image:
    return Image.open(marks / f"mark-{n}.png").convert("RGBA") if n <= 64 else coin.resize((n, n), Image.LANCZOS)
def png(im: Image.Image) -> bytes:
    b = io.BytesIO(); im.save(b, "PNG", optimize=True); return b.getvalue()
for name, n in (("32x32", 32), ("128x128", 128), ("128x128@2x", 256), ("tray", 32)):
    (out / f"{name}.png").write_bytes(png(at(n)))
# Windows: one file, each size its own picture.
sizes, data, head = (16, 20, 24, 32, 40, 48, 64, 128, 256), b"", b""
pics = [png(at(n)) for n in sizes]
at0 = 6 + 16 * len(sizes)
for n, p in zip(sizes, pics):
    head += bytes((n % 256, n % 256, 0, 0)) + (1).to_bytes(2, "little") + (32).to_bytes(2, "little") + len(p).to_bytes(4, "little") + (at0 + len(data)).to_bytes(4, "little")
    data += p
(out / "icon.ico").write_bytes(b"\0\0\1\0" + len(sizes).to_bytes(2, "little") + head + data)
# macOS: the same, with the margin its dock expects.
def mac(n: int) -> bytes:
    if n <= 64: return png(at(n))
    im, d = Image.new("RGBA", (n, n)), round(n * .84); im.paste(coin.resize((d, d), Image.LANCZOS), ((n - d) // 2,) * 2); return png(im)
body = b"".join(t + (len(p) + 8).to_bytes(4, "big") + p for t, p in ((k, mac(n)) for k, n in
    ((b"icp4", 16), (b"icp5", 32), (b"icp6", 64), (b"ic07", 128), (b"ic08", 256), (b"ic09", 512), (b"ic10", 1024), (b"ic11", 32), (b"ic12", 64), (b"ic13", 256), (b"ic14", 512))))
(out / "icon.icns").write_bytes(b"icns" + (len(body) + 8).to_bytes(4, "big") + body)
