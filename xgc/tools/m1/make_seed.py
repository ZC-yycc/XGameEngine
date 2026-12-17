#!/usr/bin/env python3
"""生成 M1 第 9 项的预登记 1,000 实体种子（v1）。

为什么单独生成并钉 SHA-256：旧轮次的 v3 种子已不在本机，无法复算旧数字；
本轮按题面公开的数据规则重新登记一份确定性种子，验收器先核对种子哈希，
避免“换种子让终态哈希对上”或事后改数据。

用法：python xgc/tools/m1/make_seed.py [--out <path>] [--check]
"""

from __future__ import annotations

import argparse
import hashlib
import json
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
XGC_ROOT = HERE.parents[1]  # xgc/tools/m1 -> xgc
sys.path.insert(0, str(XGC_ROOT / "acceptance" / "m1"))

import spec  # noqa: E402


def seed_entity(entity_id: int) -> dict:
    """种子/扩容实体：只写非缺省字段；rotation/scale 由引擎补默认值。"""
    return {
        "id": str(entity_id),
        "revision": spec.SEED_REVISION,
        "components": [
            {
                "component": spec.COMP_TRANSFORM,
                "fields": [
                    ["position", {"kind": "vec3", "value": spec.seed_position(entity_id)}]
                ],
            },
            {
                "component": spec.COMP_VELOCITY,
                "fields": [
                    ["linear", {"kind": "vec3", "value": spec.VELOCITY_LINEAR}]
                ],
            },
            {
                "component": spec.COMP_NAME,
                "fields": [["value", {"kind": "string", "value": spec.entity_name(entity_id)}]],
            },
        ],
    }


def build_seed() -> dict:
    payload = {
        "revision": spec.SEED_REVISION,
        "next_id": spec.SEED_IDS[-1] + 1,
        "entities": [seed_entity(i) for i in spec.SEED_IDS],
    }
    return {"format_version": 7, "kind": "world", "payload": payload}


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--out", default=str(spec.SEED_PATH))
    parser.add_argument("--check", action="store_true", help="只校验现有种子哈希，不重写")
    args = parser.parse_args()
    out = Path(args.out)
    if args.check:
        raw = out.read_bytes()
        digest = hashlib.sha256(raw).hexdigest()
        ok = digest == spec.SEED_SHA256
        print(f"seed={out} sha256={digest} pinned={spec.SEED_SHA256} ok={ok}")
        return 0 if ok else 1
    data = build_seed()
    # 确定性输出：键序固定、无空白，末尾换行；同输入逐字节相同。
    raw = (json.dumps(data, ensure_ascii=False, separators=(",", ":")) + "\n").encode("utf-8")
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_bytes(raw)
    digest = hashlib.sha256(raw).hexdigest()
    print(f"wrote {out} ({len(raw)} bytes) sha256={digest}")
    print(f"entities={len(data['payload']['entities'])} next_id={data['payload']['next_id']}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
