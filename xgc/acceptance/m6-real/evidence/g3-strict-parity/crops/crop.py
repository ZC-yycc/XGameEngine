"""从已归档的旧截图和游戏相机回放截图中放大港口阴影余差。"""

import argparse
from pathlib import Path

from PIL import Image, ImageChops


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("out", type=Path, help="保存裁剪图的位置")
    out = parser.parse_args().out
    evidence = Path(__file__).resolve().parents[2]
    old = Image.open(evidence / "legacy-gpu/harbor-300-r1.png").convert("RGB")
    new = Image.open(evidence / "xgc-gpu/voyage-895-r1/frame-300.png").convert("RGB")
    box = (760, 250, 900, 365)
    old_crop, new_crop = old.crop(box), new.crop(box)
    amplified = ImageChops.difference(old_crop, new_crop).point(lambda v: min(255, v * 6))
    width, height = old_crop.size
    image = Image.new("RGB", (width * 3, height * 3 * 3 + 20), (30, 30, 30))
    for index, crop in enumerate((old_crop, new_crop, amplified)):
        scaled = crop.resize((width * 3, height * 3), Image.Resampling.NEAREST)
        image.paste(scaled, (0, index * (height * 3 + 10)))
    image.save(out)


if __name__ == "__main__":
    main()
