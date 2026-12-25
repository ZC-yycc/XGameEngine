# 2026-12-25 全量复测校准收据

> 目的：以当前源码（HEAD `f54db28`，提交时工作区干净并与 `origin/master` 同步）为准，复跑静态门禁、全量测试、CLI 事实与 M0/S1/S2/S3/S4/S6 基准，核对并修订 `CUTOVER.md` / `STATUS.md` / `AGENTS.md` / `docs/` 中的过期数字。**不关闭任何割接门槛**。
>
> 对应记录：[`CUTOVER.md`](../../CUTOVER.md) 文末「2026-12-25 全量复测校准」。

## 环境

| 项 | 值 |
|---|---|
| 主机 | Intel i7-10700（8C/16T）/ 32 GiB RAM / Windows 10 19045 x64 |
| 工具链 | rustc 1.98.1 / cargo 1.98.1（stable-x86_64-pc-windows-msvc） |
| GPU / 驱动 | NVIDIA GeForce RTX 2060 6 GB / Vulkan / NVIDIA 610.88 |
| 时间窗 | 2026-12-25 18:31–19:17 CST |
| 负载说明 | 共享机器上另有其它进程负载；性能 p99 可能高于独占收据（S1 50k GPU 有 2 个偏高样本），判定仍按原预算执行 |

## 复跑命令

```powershell
cd xgc
$env:CARGO_INCREMENTAL = '0'
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"

cargo fmt --all -- --check
cargo check --locked --offline --workspace --all-targets -j 2
cargo clippy --locked --offline --workspace --all-targets -j 2 -- -D warnings
cargo run --locked --offline -j 2 -p xgc-xtask -- check

$env:RUST_TEST_THREADS = '1'
cargo test --locked --offline --workspace --all-targets -j 2 -- --test-threads=1

# 以下为 Release 基准
cargo test --locked --offline --release -j 2 -p xgc-world -p xgc-sim -p xgc-xtask --test m0_bench -- --ignored --nocapture --test-threads=1
cargo test --locked --offline --release -j 2 -p xgc-sim --test steady_state --test hash_allocation -- --include-ignored --nocapture --test-threads=1
cargo test --locked --offline --release -j 2 -p xgc-sim --test physics_yard physics_yard_mid -- --ignored --nocapture --test-threads=1   # x3
$env:XGC_S1_INSTANCES='50000'; $env:XGC_S1_WARMUP='3'; $env:XGC_S1_SAMPLES='7'
cargo test --locked --offline --release -j 2 -p xgc-render --test static_city static_city -- --ignored --nocapture --test-threads=1
$env:XGC_S1_GPU_TIMESTAMPS='1'; $env:XGC_S1_SAMPLES='5'
cargo test --locked --offline --release -j 2 -p xgc-render --test static_city static_city -- --ignored --nocapture --test-threads=1
$env:XGC_S1_INSTANCES='200000'; $env:XGC_S1_WARMUP='100'; $env:XGC_S1_SAMPLES='20'
cargo test --locked --offline --release -j 2 -p xgc-render --test static_city static_city -- --ignored --nocapture --test-threads=1
cargo test --locked --offline --release -j 2 -p xgc-host --test script_city script_city_batch_10k -- --ignored --nocapture --test-threads=1   # x3
cargo test --locked --offline --release -j 2 -p xgc-host --test crowd -- --ignored --nocapture --test-threads=1
$env:XGC_S6_GPU_TIMESTAMPS='1'
cargo test --locked --offline --release -j 2 -p xgc-editor --lib -- 'app::editor_city_tests::editor_city_50k' --exact --ignored --nocapture --test-threads=1
```

根仓库级门禁：`powershell -File tools/check-docs.ps1 -Enforce`、`powershell -File tools/check-no-compat.ps1 -Enforce`。

CLI 事实采集使用本轮重建的 `xgc/target/debug/xgc.exe`：`schema` / `plan`（两次）/ `run 60` / `check` / `check ..\projects\XGame` / `gpu-env` / `mcp --project acceptance\real-project\LanternHarbor-xgc`（发送 `initialize` + `tools/list`）/ `migrate … --dry-run`。`gpu-env` 缺省写出的 `acceptance/env.json` 与本轮之前不存在，采集后已删除。

## 结果摘要

### 静态门禁

- `fmt` / `check --all-targets` / `clippy -D warnings` / `xtask check` 全部 exit 0。
- `xtask check`：**589 个 Rust 文件，最大 964 行**（`crates/xgc-render/src/glb/animation.rs`）；**22 个文件超出 600 行软上限**（仅 WARN；硬上限 1000 未触发）；17 个 crate 依赖方向正确；schema 31 类型 / 81,617 字节（去末尾换行），两次导出逐字节相同。
- 根文档门禁 0 错误 / 0 警告；反兼容 471 命中，基线内（未升）。

### 全量测试

`235` 个测试目标：**1,238 passed / 0 failed / 37 ignored**，exit 0（18:54:40–19:06:32，含构建）。复现 2026-12-22 收据。完整日志：[`full-tests.log`](full-tests.log)。

### CLI 事实

见 [`cli-facts.txt`](cli-facts.txt)：schema 81,618 字节（含末尾换行）/ 31 类型；`plan` 15 系统 / 11 批 + 宿主（两次 SHA-256 同为 `a307b057794b769d61f3f41cf3902d57d9cdc5bd4b9e2fa4e9e5c8a14376da10`）；`run 60` 哈希 `f4bc029f5f995b91`；`check` 31 组件 OK；`check projects\XGame` `scenes=4 entities=35 prefabs=1 scripts=8 assets=18 problems=0`；MCP 25 个工具；迁移干跑 `lua-api: legacy=182 registered=182 missing=0 standard_only=0 extra=0`；CLI 注册 35 个子命令、usage 列 21 个、`--help` 按未知命令退出 2。

### 性能基准

| 基准 | 本轮实测 | 预算 | 判定 |
|---|---|---|---|
| M0 百万字段读 | median 876.8 µs | ≤1 ms | 通过 |
| M0 十万实体层级传播 | median 1.1802 ms | ≤2 ms | 通过 |
| M0 schema 导出 | 31 类型 / 81,617 B，median 394.4 µs | ≤50 ms | 通过 |
| 稳态分配 / 吞吐 | 0 次 / 0 B；600 帧 13.5908 ms（0.023 ms/帧） | 0 / 分布 | 通过 |
| S2 中档（3 轮） | 固定步 p99 5.138 / 5.101 / 5.240 ms；Rapier p99 0.252 / 0.240 / 0.256 ms；首步 108.2–108.4 ms；0/0 | 6.7 / 4 / 200 ms | 通过 |
| S1 50k CPU | 入口到提交 p50 0.5291 / p99 0.6199 ms | ≤6.7 ms | 通过 |
| S1 50k GPU 时间戳 | pass 总和 p99 6.755968 ms；首尾 p99 8.040320 ms | ≤11 ms | 通过 |
| S1 200k GPU 时间戳 | pass 总和 p99 **21.190816 ms**（稳定段 ~13.2–14.9 ms；首尾 p99 22.356672） | ≤11 ms | **未达（开放）** |
| S3 Crowd 单轮 | 渲染入口 p99 6.289 ms；固定步到提交 p99 6.351 ms；姿态隔离 p99 **13.040 ms** | 6.7 / 2 ms | 姿态隔离**未达（开放）** |
| S4（3 轮） | host_step p99 中位 0.281 ms；script_phase p99 中位 **0.248 ms**；加载 28.5–32.8 ms；49 次 / 2,648 B 每帧 | 6.7 / 0.5 / 200 ms | 通过 |
| S6 单轮 | 项目打开 p99 295.017 ms；UI 五项 p99 ≤0.483 ms；GPU pass 合计 p99 0.209 ms；峰值 WS 402,780,160 B | 500 / 8 / 4 ms / 1 GiB | 通过（present 仍未测） |

原始日志：[`m0.log`](m0.log)、[`steady-state.log`](steady-state.log)、[`s1-50k-cpu.log`](s1-50k-cpu.log)、[`s1-50k-gpu.log`](s1-50k-gpu.log)、[`s1-200k-gpu.log`](s1-200k-gpu.log)、[`s2-round1.log`](s2-round1.log)–[`s2-round3.log`](s2-round3.log)、[`s3-round1.log`](s3-round1.log)、[`s4-round1.log`](s4-round1.log)–[`s4-round3.log`](s4-round3.log)、[`s6.log`](s6.log)、[`cli-facts.txt`](cli-facts.txt)。

关键哈希核对（与既有收据一致）：S1 50k 画面 `14d291c3ed90bc3f` / 世界 `749182ba5e12d040`；S1 200k 画面 `c405258dbb22d4e3` / 世界 `1b48721164396680`；S2 初始 `7918e27c891574d5`、预热与末态 `d7fe20bac91574d5`；S3 暖态画面 `e3d4bea8181935aa`、世界 `237957b9916bf134` / `c48bae55116bf134` / `4e517021916bf134`；S4 脚本 `ddb35c3a8cba6fe5`、end `95151c3a8cba6fe5`；S6 终态 `ac57d14b6fbfaecc`。

## 未重跑与边界

- 未重跑：S5 流式（需 2 GiB 夹具、3,600 步）、M3 实窗鼠标 / Gizmo 演练、M6 `repro.sh` / 冻结回滚演练、M1 Agent 旧参考复现、跨机隔离、原生窗口 present / 编辑态操控 / 进程独占显存。这些项的既有结论与开放状态不变。
- S3 仅 1 轮（非五轮正式统计）；S6 为单轮带时间戳；共享机负载会抬高 p99。

## 本轮修订的文档

- [`xgc/CUTOVER.md`](../../CUTOVER.md)：新增「2026-12-25 全量复测校准」及顶部现行出口指针。
- [`xgc/STATUS.md`](../../STATUS.md)：指标表校准为本次实测；进度百分比标注为第 211 轮主观估计、未重评。
- [`xgc/AGENTS.md`](../../AGENTS.md)：删除过期最大行数与旧「当前下一步」，同步 CUTOVER 当前开放项；CI 条目改为 13 个 CPU 包 + `xgc-audio --lib` + 14 个 render 目标；记录 toolchain 漂移。
- [`.github/workflows/xgc.yml`](../../../.github/workflows/xgc.yml)：注释「15 个 crate」→「17 个 crate」；toolchain 注释记录 CI 1.95.0 与本机 1.98.1 的漂移（未改 pin）。
- [`xgc/docs/README.md`](../../docs/README.md)、[`reference.md`](../../docs/reference.md)、[`user-guide.md`](../../docs/user-guide.md)、[`xgc/README.md`](../../README.md)：同步测试数、工具数、schema / plan 口径、文件行数告警、toolchain 漂移与 `--help` 实测行为，并补充校准指针。

## 发现但未改动代码

- 22 个 Rust 文件超过 600 行软上限（最大 964 行）；`xtask` 只 WARN、硬上限 1000 未触发。本轮只校准文档，不拆分文件。
- CI 固定 Rust 1.95.0，本机 1.98.1；未修改 pin（改动需单独验证 CI 端通过）。
