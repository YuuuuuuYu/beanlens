"""beanlens.svg에서 운영체제별 아이콘을 만든다. 그림을 고쳤을 때만 돌리고 결과를 함께 커밋한다.

    pip install cairosvg pillow && python packaging/icon/make.py
"""
import io
import struct
from pathlib import Path

import cairosvg
from PIL import Image

HERE = Path(__file__).parent


def draw(size):
    name = "beanlens-small.svg" if size <= 32 else "beanlens.svg"
    return cairosvg.svg2png(url=str(HERE / name), output_width=size, output_height=size)


def ico(path, sizes):
    pngs = [draw(s) for s in sizes]
    at = 6 + 16 * len(sizes)
    head = struct.pack("<HHH", 0, 1, len(sizes))
    for s, p in zip(sizes, pngs):
        head += struct.pack("<BBBBHHII", s % 256, s % 256, 0, 0, 1, 32, len(p), at)
        at += len(p)
    path.write_bytes(head + b"".join(pngs))


def icns(path):
    kinds = [("icp4", 16), ("icp5", 32), ("ic11", 32), ("ic12", 64), ("ic07", 128), ("ic13", 256), ("ic08", 256),
             ("ic14", 512), ("ic09", 512), ("ic10", 1024)]
    body = b""
    for kind, size in kinds:
        p = draw(size)
        body += kind.encode() + struct.pack(">I", len(p) + 8) + p
    path.write_bytes(b"icns" + struct.pack(">I", len(body) + 8) + body)


ico(HERE / "beanlens.ico", [16, 20, 24, 32, 40, 48, 64, 128, 256])
icns(HERE / "beanlens.icns")
(HERE / "beanlens.png").write_bytes(draw(256))
for f in ("beanlens.ico", "beanlens.icns"):
    im = Image.open(io.BytesIO((HERE / f).read_bytes()))
    print(f, im.size, (HERE / f).stat().st_size)
