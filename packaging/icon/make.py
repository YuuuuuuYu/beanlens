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


ico(HERE / "beanlens.ico", [16, 20, 24, 32, 40, 48, 64, 128, 256])
(HERE / "beanlens.png").write_bytes(draw(256))
# Microsoft Store 묶음에 드는 그림
store = HERE.parent / "windows" / "store" / "Assets"
store.mkdir(exist_ok=True)
for name, size in [("StoreLogo", 50), ("Square150x150Logo", 150), ("Square44x44Logo", 44),
                   ("Square44x44Logo.targetsize-44_altform-unplated", 44),
                   ("Square44x44Logo.targetsize-256_altform-unplated", 256)]:
    (store / f"{name}.png").write_bytes(draw(size))
im = Image.open(HERE / "beanlens.ico")
print(im.size, (HERE / "beanlens.ico").stat().st_size)
