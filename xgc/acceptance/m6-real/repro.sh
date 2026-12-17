#!/usr/bin/env bash
# LanternHarbor M6 可复跑脚本（默认纯 CPU；--with-gpu 追加截图对照，需独占 GPU）。
#
# 用法（仓库根目录）：
#   bash xgc/acceptance/m6-real/repro.sh                 # 新时间戳目录，纯 CPU
#   bash xgc/acceptance/m6-real/repro.sh --with-gpu      # 追加旧/新 GPU 截图、image-diff、parity
#
# 约定：
# - 输出只写 `tmp/xgc-m6-real/repro-<时间戳>/`（已存在则拒绝，绝不覆盖历史回执）；
# - 旧格式项目由 `generate.py` 确定性重建到 `xgc/acceptance/real-project/LanternHarbor`
#   （GUID 固定、资产字节固定；脚本会先清空该目录再写，所以 README 放在上一级）；
# - 旧端二进制不在仓库里，默认找 `tmp/xgc-m6-samples-next/actual-7da5eba/legacy-build/.../xgame-editor.exe`，
#   找不到则跳过旧端步骤并打印 SKIP（迁移源/回执仍会重建；旧端可参考 `tmp/xgc-m6-samples-next/build_legacy.sh`）；
# - 退出码：0 = 所有必须步骤 exit 0 且 drill 断言全过；1 = 有步骤失败（详见 exit-codes.txt 与 logs/）。
set -u
REPO=$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")/../../.." && pwd)
cd "$REPO" || exit 2
TS=${TS:-$(date +%Y%m%d-%H%M%S)}
OUT=${OUT:-tmp/xgc-m6-real/repro-$TS}
WITH_GPU=0
for a in "$@"; do
  case "$a" in
    --with-gpu) WITH_GPU=1 ;;
    *) echo "未知参数：$a（只支持 --with-gpu）" >&2; exit 2 ;;
  esac
done
if [ -e "$OUT" ]; then echo "输出目录已存在，拒绝覆盖历史回执：$OUT" >&2; exit 2; fi
mkdir -p "$OUT/logs"
XGC=${XGC:-xgc/target/debug/xgc.exe}
PLAYER=${PLAYER:-xgc/target/debug/xgc-player.exe}
LEGACY=${LEGACY_EDITOR:-tmp/xgc-m6-samples-next/actual-7da5eba/legacy-build/target/debug/xgame-editor.exe}
SRC=xgc/acceptance/real-project/LanternHarbor
IN=xgc/acceptance/real-project/inputs
MIG="$OUT/migrated/LanternHarbor"
: > "$OUT/exit-codes.txt"
FAIL=0

step() { # step <名称> <期望退出码:0|any> <命令...>
  local name=$1 expect=$2; shift 2
  local log="$OUT/logs/$name.log"
  { printf '$ %s\n' "$*"; "$@"; } >"$log" 2>&1
  local rc=$?
  printf '%-28s exit=%s\n' "$name" "$rc" >> "$OUT/exit-codes.txt"
  printf '[%s] exit=%s log=%s\n' "$name" "$rc" "$log"
  if [ "$expect" = "0" ] && [ "$rc" -ne 0 ]; then FAIL=1; echo "  ^ FAIL（期望 exit 0）"; fi
  return 0
}

echo "== output: $OUT"
# 1) 重建旧格式项目 + 输入（确定性）
step generate 0 python xgc/acceptance/real-project/generate.py
# 2) 旧端 check（只读）
if [ -x "$LEGACY" ]; then
  step legacy-check 0 "$LEGACY" --check "$SRC"
else
  echo "SKIP legacy-check（未找到旧端编辑器：$LEGACY）"
fi
# 3) 迁移：dry-run（不写盘）→ 正式迁移
step migrate-dry-run 0 "$XGC" migrate "$SRC" "$MIG" --dry-run
if [ -e "$MIG" ]; then echo "FAIL: --dry-run 竟写出目标目录 $MIG" | tee -a "$OUT/exit-codes.txt"; FAIL=1; else echo "dry-run wrote nothing: OK" >> "$OUT/exit-codes.txt"; fi
step migrate 0 "$XGC" migrate "$SRC" "$MIG"
# 4) 迁移后 check（只读）
step check 0 "$XGC" check "$MIG"
# 5) CPU 回放：原生项目（trace.txt 含逐帧世界哈希 + PCM）
step replay-native 0 "$PLAYER" "$MIG" 895 --replay "$IN/voyage-895.input" "$OUT/replay-native"
# 6) 打包 + 整包 CPU 回放；G1 修复后脚本字符串引用的 WAV 应入包，原生/整包 trace（含 PCM）应逐字节一致
step pack 0 "$XGC" pack "$MIG" "$OUT/deliverable/package"
step replay-cooked 0 "$PLAYER" "$OUT/deliverable/package" 895 --replay "$IN/voyage-895.input" "$OUT/replay-cooked"
cmp -s "$OUT/replay-native/trace.txt" "$OUT/replay-cooked/trace.txt" && echo "native==cooked trace (full, incl. PCM): OK" >> "$OUT/exit-codes.txt" || { echo "FAIL: native/cooked trace 不一致（含 PCM）" | tee -a "$OUT/exit-codes.txt"; FAIL=1; }
WAVS=$(find "$OUT/deliverable/package/Resources/Audio" -name '*.wav' -type f 2>/dev/null | wc -l | tr -d ' ')
AUDIO_ERR=$(grep -c 'audio: ' "$OUT/logs/replay-cooked.log" || true)
if [ "$WAVS" -ne 2 ] || [ "$AUDIO_ERR" -ne 0 ]; then echo "FAIL: G1 音频闭包异常（包内 WAV=$WAVS，cooked audio 错误=$AUDIO_ERR）" | tee -a "$OUT/exit-codes.txt"; FAIL=1; else echo "G1 closure: 2 WAV in package, 0 audio errors: OK" >> "$OUT/exit-codes.txt"; fi
# 7) 冻结 / 发布替换 / 回滚 / 中断恢复 / 篡改拒绝（全 CPU）
step drill 0 python xgc/acceptance/m6-real/publish_rollback_drill.py --migrated "$MIG" --inputs "$IN" --work "$OUT/drill"

if [ "$WITH_GPU" = "1" ]; then
  echo "== GPU 段（必须独占 GPU、串行；每步起止见 $OUT/gpu-timeline.txt）"
  mkdir -p "$OUT/legacy-gpu" "$OUT/xgc-gpu" "$OUT/diff"
  gpu_step() { # gpu_step <名称> <期望:0|any> <命令...>
    local name=$1 expect=$2; shift 2
    printf '=== %s start %s\n' "$name" "$(date +%H:%M:%S)" >> "$OUT/gpu-timeline.txt"
    step "gpu-$name" "$expect" "$@"
    printf '=== %s end %s\n' "$name" "$(date +%H:%M:%S)" >> "$OUT/gpu-timeline.txt"
  }
  # 旧端：harbor 300/301；lighthouse 350（旧端无 --scene，复制项目改 entry_scene 后运行）
  gpu_step legacy-harbor-300 0 "$LEGACY" --headless --frames 300 --shot-size 1280x720 --screenshot "$OUT/legacy-gpu/harbor-300.png" --report "$OUT/legacy-gpu/harbor-300.json" --input-script "$IN/harbor-300.json" "$SRC"
  gpu_step legacy-harbor-301 0 "$LEGACY" --headless --frames 301 --shot-size 1280x720 --screenshot "$OUT/legacy-gpu/harbor-301.png" --report "$OUT/legacy-gpu/harbor-301.json" --input-script "$IN/harbor-301.json" "$SRC"
  mkdir -p "$OUT/legacy-lighthouse-entry"
  cp -r "$SRC" "$OUT/legacy-lighthouse-entry/LanternHarbor"
  sed -i 's#entry_scene: "Scenes/harbor.ron"#entry_scene: "Scenes/lighthouse.ron"#' "$OUT/legacy-lighthouse-entry/LanternHarbor/project.ron"
  gpu_step legacy-lighthouse-350 0 "$LEGACY" --headless --frames 350 --shot-size 1280x720 --screenshot "$OUT/legacy-gpu/lighthouse-350.png" --report "$OUT/legacy-gpu/lighthouse-350.json" --input-script "$IN/lighthouse-350.json" "$OUT/legacy-lighthouse-entry/LanternHarbor"
  # XGC：整段 voyage 895 回放抓 300/560/895；另 300/301 独立回放做边沿对照
  gpu_step xgc-voyage-895 0 "$PLAYER" "$MIG" 895 --replay "$IN/voyage-895.input" "$OUT/xgc-gpu/voyage-895" --capture 300,560,895
  gpu_step xgc-harbor-300 0 "$PLAYER" "$MIG" 300 --replay "$IN/harbor-300.input" "$OUT/xgc-gpu/harbor-300" --capture 300
  gpu_step xgc-harbor-301 0 "$PLAYER" "$MIG" 301 --replay "$IN/harbor-301.input" "$OUT/xgc-gpu/harbor-301" --capture 301
  # 同分辨率/同取景：旧 300 vs 新 300；旧灯塔 350 vs 新 voyage 895（相对灯塔段 351 步；S 键 274-308 后船已静止，两帧可比）
  step image-diff-harbor-300 0 bash -c "\"$XGC\" image-diff \"$OUT/legacy-gpu/harbor-300.png\" \"$OUT/xgc-gpu/harbor-300/frame-300.png\" > \"$OUT/diff/harbor-300.diff.txt\""
  step image-diff-harbor-301 0 bash -c "\"$XGC\" image-diff \"$OUT/legacy-gpu/harbor-301.png\" \"$OUT/xgc-gpu/harbor-301/frame-301.png\" > \"$OUT/diff/harbor-301.diff.txt\""
  step image-diff-lighthouse-895 0 bash -c "\"$XGC\" image-diff \"$OUT/legacy-gpu/lighthouse-350.png\" \"$OUT/xgc-gpu/voyage-895/frame-895.png\" > \"$OUT/diff/lighthouse-895.diff.txt\""
  # 严格 parity 是诊断项（内部 0.01% 默认线；不达见 README，不抬线）
  step parity-harbor-300 any bash -c "\"$XGC\" parity \"$OUT/legacy-gpu/harbor-300.png\" \"$OUT/xgc-gpu/harbor-300/frame-300.png\" > \"$OUT/diff/harbor-300.parity.txt\" 2>&1"
  step parity-lighthouse-895 any bash -c "\"$XGC\" parity \"$OUT/legacy-gpu/lighthouse-350.png\" \"$OUT/xgc-gpu/voyage-895/frame-895.png\" > \"$OUT/diff/lighthouse-895.parity.txt\" 2>&1"
  # 整包 GPU 回放：截图/HUD 应与原生逐字节相同；G1 修复后 PCM 也应与原生一致（本 GPU 分支未在 G1 修复后重跑）
  gpu_step cooked-voyage-895 0 "$PLAYER" "$OUT/deliverable/package" 895 --replay "$IN/voyage-895.input" "$OUT/xgc-gpu/cooked-voyage-895" --capture 300,560,895
  {
    echo "== 截图 SHA-256（旧端 r1/r2 与 XGC/cooked 对照）"
    sha256sum "$OUT"/legacy-gpu/*.png "$OUT"/xgc-gpu/*/frame-*.png 2>/dev/null
    echo "== 原生 vs cooked 世界/渲染/HUD 是否逐字节一致（应无差异）"
    for f in frame-300.png frame-560.png frame-895.png frame-300.hud.txt frame-560.hud.txt frame-895.hud.txt; do
      cmp -s "$OUT/xgc-gpu/voyage-895/$f" "$OUT/xgc-gpu/cooked-voyage-895/$f" && echo "same: $f" || echo "DIFF: $f"
    done
  } > "$OUT/hashes-and-compare.txt" 2>&1
fi

echo "== summary"
cat "$OUT/exit-codes.txt"
if [ "$FAIL" = "0" ]; then echo "REPRO OK: $OUT"; exit 0; else echo "REPRO FAILED: $OUT"; exit 1; fi
