# task-10（G1 cooked 音频闭包）证据

2026-12-18 02:28–02:48，在 `LanternHarbor` 上修复并复验 G1：`xgc pack` / `cook` 依赖闭包现在会扫描运行时脚本字符串里的项目相对资产路径。修复前（旧实现）与修复后（新实现）的原始日志、包清单、trace 与哈希都在本目录；旧实现下的红例（`red-old/`）保留为对照。

## 目录

| 路径 | 内容 |
|---|---|
| `red-old/` | 旧实现（02:06 构建的 `xgc.exe`）在 `LanternHarbor` 上的包与回放：`pack: 35 个文件`、包 36 文件无 `Resources/Audio/`、`replay.err` 含 `bell.wav`/`tide.wav` 2 条读取失败、895 行 trace 的 `pcm_nonzero` 全 0（`trace.txt`，SHA-256 `f7228764…`） |
| `red-test.log` | 旧 `cook.rs` + 新测试：`running 10 tests`，7 passed / 3 failed（退出 101）；3 个新测试先红 |
| `green-test.log` | 新 `cook.rs` + 新测试：`10 passed; 0 failed`（退出 0） |
| `xgc-asset-test.log` | `cargo test -p xgc-asset`：14 个测试全过（含脚本字符串扫描单元测试） |
| `build-xgc.log` | `cargo build -p xgc-cli --bin xgc`（02:45:45 产出 debug `xgc.exe`，39,194,112 B） |
| `build-player.log` | `cargo build -p xgc-player` 失败记录（`xgc-player.exe` 被另一 agent 的 37255 步 probe 占用，未重建；本任务未改 player） |
| `g1-manual/` | 新 `xgc.exe` + 现有 `xgc-player.exe` 的手工验证日志：check、pack（39 文件）、原生/整包 CPU 回放（日志 0 条 `audio:`） |
| `repro-task10-g1b/` | `TS=task10-g1b bash xgc/acceptance/m6-real/repro.sh` 的产物子集：`exit-codes.txt`（12 行：9 条命令 `exit=0` + 3 条 OK）、`logs/`、`trace-native.txt` / `trace-cooked.txt`（逐字节相同，SHA-256 `7e0f9409…`）、`drill-summary.json`、`deliverable-package.manifest.json` / `.sha256`（40 文件，聚合 `7fbb0473…`） |
| `clippy.log` | `cargo clippy -p xgc-asset -p xgc-cli --all-targets --locked --offline -j 1 -- -D warnings`（在 `xgc/` 工作区根执行）：exit 0，无警告 |
| `no-compat.log` | `powershell -NoProfile -File tools/check-no-compat.ps1 -Enforce`：exit 0，`no new debt`（total 471 hits in 7 patterns，与基线一致） |
| `package-audio/` | 新包内与音频闭包相关的文件：`Resources/Audio/{bell,tide}.wav` + 各自 `.meta`、`cook.json`、`manifest.40files.txt` |
| `hashes.txt` | 关键文件 SHA-256 汇总 |

## 修复前后关键数字

| 项 | 修复前（旧实现） | 修复后（task-10） |
|---|---|---|
| `xgc pack` 内容文件 | 35（含 2 个 XGCB 世界） | **39**（+ `bell.wav`、`bell.wav.meta`、`tide.wav`、`tide.wav.meta`） |
| 包清单文件数 / 聚合摘要 | 36 文件 / 无 Audio | **40 文件**（含 `cook.json`）/ 冻结 v1 聚合 **`7fbb0473efb294497fa16132836b59ad107cb3b201b472f217c07042e33d1265`** |
| 整包 CPU 回放 trace | 895 行、PCM 全 0（`f7228764…`） | 895 行、**与原生 trace 逐字节相同**（`7e0f94097acbe9750bc9560c54e09c72da5e34d7ef1f842f14ad4d7cdd933b39`） |
| 整包回放 audio 日志 | 2 条读取失败（bell/tide） | **0 条** |
| PCM 非零区间 | 无 | `[35,82] [153,200] [278,325] [615,658] [735,778] [875,895]`；活跃 253 步；`sum(pcm_nonzero)=201703`，与原生逐行相等 |
| 世界终态哈希 / 末行 | `ae1dbd92756eec12` / `… 800 0 14d5bceae7b5b1a5` | `ae1dbd92756eec12` / `… 800 799 1bf6eb7123965ced` |

WAV：`bell.wav` 70,604 B `a15dbfbd648aaee13b0d1b7e126ba6c2c5879103822bc849411a12c9346445a1`；`tide.wav` 132,344 B `f657e665303de701ecb6fb29f809d09edb07c89afa80c2dd243280f1feb8075b`。

## 红 → 绿 命令（可复跑）

```sh
# 红：旧 cook.rs + 新测试（先备份修复后的 cook.rs 再 git checkout 旧实现）
cargo test -p xgc-cli --test cooked_publish --locked --offline -j 1        # 7 passed; 3 failed; exit 101
# 绿：恢复修复后的 cook.rs
cargo test -p xgc-cli --test cooked_publish --locked --offline -j 1        # 10 passed; 0 failed; exit 0
cargo test -p xgc-asset --locked --offline -j 1                            # 14 passed; 0 failed; exit 0
cargo build -p xgc-cli --bin xgc --locked --offline -j 1                   # exit 0
cargo clippy -p xgc-asset -p xgc-cli --all-targets --locked --offline -j 1 -- -D warnings   # exit 0，0 警告
TS=task10-g1b bash xgc/acceptance/m6-real/repro.sh                         # exit 0；含整包回放与 WAV 闭包断言
# no-compat 门禁（仓库根）：powershell -NoProfile -File tools/check-no-compat.ps1 -Enforce → exit 0，no new debt
```

> clippy 须在 `xgc/` 工作区根执行（仓库根是旧引擎 workspace，`-p xgc-asset` 会报 `did not match any packages`）。

说明：`red-test.log` 的 3 个失败分别对应 `xgc/crates/xgc-cli/tests/cooked_publish.rs` 新增的 3 个测试（`script_audio_reference_is_packed_with_the_world`、`script_string_scan_only_follows_real_asset_references`、`script_string_assets_expand_prefabs_and_transitive_scripts`）。修复后的完整复跑与 drill 见 `repro-task10-g1b/` 与 `../drill/`（旧实现 drill 保留在 `../drill-pre-g1/`）。
