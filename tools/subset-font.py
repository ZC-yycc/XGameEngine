"""仅在扩充界面字形时运行。Python 3.12 与 fonttools 4.60.1，构建和导出不依赖二者。

原件来自 https://github.com/notofonts/noto-cjk/tree/Sans2.004/Sans/OTF/SimplifiedChinese
提供原版 NotoSansCJKsc-Regular.otf 路径。附加的 UTF-8 文件可用于收集动态文本。
"""
import argparse
import hashlib
from pathlib import Path

from fontTools import subset
from fontTools.ttLib import TTFont

ROOT = Path(__file__).resolve().parents[1]
CRATES = ROOT / "xgc/crates"
NAME = "XGC UI Fallback"
POSTSCRIPT = "XGCUIFallback-Regular"
SOURCE = "2c76254f6fc379fddfce0a7e84fb5385bb135d3e399294f6eeb6680d0365b74b"


def repertoire(extra):
    paths = [
        ROOT / "projects/Dawnline/locales.ron",
        ROOT / "projects/XGame/locales.ron",
        CRATES / "xgc-editor/src/app/project_manager/locales.ron",
        CRATES / "xgc-base/src/language.rs",
        CRATES / "xgc-host/src/window/settings/words.rs",
        CRATES / "xgc-render/src/font.rs",
        *extra,
    ]
    for module in ["xgc-editor", "xgc-player"]:
        paths.extend((CRATES / module / "src").rglob("*.rs"))
    chars = set(range(32, 127))
    for path in paths:
        text = path.read_text(encoding="utf-8-sig")
        chars.update(ord(c) for c in text if not c.isspace())
    return chars


def rename(font):
    # 保留原件版权、许可及来源。字体家族、PostScript 和 CFF 内部名称统一改名。
    table = font["name"]
    new_names = {1: NAME, 2: "Regular", 3: POSTSCRIPT + "-2.004", 4: NAME + " Regular", 6: POSTSCRIPT}
    for key, value in new_names.items():
        table.removeNames(nameID=key)
        table.setName(value, key, 3, 1, 0x409)
    cff = font["CFF "].cff
    top = cff[0]
    cff.fontNames[0] = POSTSCRIPT
    top.FullName = new_names[4]
    top.FamilyName = NAME
    for item in top.FDArray:
        item.FontName = POSTSCRIPT + "-" + item.FontName.rsplit("-", 1)[-1]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("font", type=Path)
    parser.add_argument("extra", type=Path, nargs="*")
    args = parser.parse_args()
    if hashlib.sha256(args.font.read_bytes()).hexdigest() != SOURCE:
        raise SystemExit("原件与 Noto Sans CJK SC Regular 2.004 不符")
    font = TTFont(args.font, recalcTimestamp=False)
    available = font.getBestCmap().keys()
    chars = repertoire(args.extra)
    if missing := chars - available:
        raise SystemExit("原字库缺少 " + " ".join(f"U+{c:04X}" for c in sorted(missing)))
    # 额外覆盖常用西里尔字母、平假名和片假名，含动态名称中的大小写变化。
    chars.update(c for c in available if 0x400 <= c <= 0x45F or 0x3040 <= c <= 0x30FF)
    options = subset.Options()
    options.name_IDs = list(range(15))
    options.layout_features = []
    options.hinting = False
    sub = subset.Subsetter(options=options)
    sub.populate(unicodes=chars)
    sub.subset(font)
    rename(font)
    output = CRATES / "xgc-render/fonts/XGCUIFallback.otf"
    font.save(output)
    print(output.name, len(chars), output.stat().st_size, hashlib.sha256(output.read_bytes()).hexdigest())


if __name__ == "__main__":
    main()
