# 2026-12-25 XGC 性能测量

以下实测来自提交 `f54db28`，用于追溯性能变化。现行判据见[验收说明](../README.md#中档预算)。

## 环境

| 项 | 值 |
|---|---|
| 主机 | Intel i7-10700（8C/16T）/ 32 GiB RAM / Windows 10 19045 x64 |
| 工具链 | rustc 1.98.1 / cargo 1.98.1（stable-x86_64-pc-windows-msvc） |
| GPU / 驱动 | NVIDIA GeForce RTX 2060 6 GB / Vulkan / NVIDIA 610.88 |
| 时间窗 | 2026-12-25 18:31–19:17 CST |
| 负载说明 | 共享机器上另有其它进程负载；性能 p99 可能高于独占收据（S1 50k GPU 有 2 个偏高样本），判定仍按原预算执行 |

## 性能基准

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

原始日志：[`m0.log`](m0.log)、[`steady-state.log`](steady-state.log)、[`s1-50k-cpu.log`](s1-50k-cpu.log)、[`s1-50k-gpu.log`](s1-50k-gpu.log)、[`s1-200k-gpu.log`](s1-200k-gpu.log)、[`s2-round1.log`](s2-round1.log)–[`s2-round3.log`](s2-round3.log)、[`s3-round1.log`](s3-round1.log)、[`s4-round1.log`](s4-round1.log)–[`s4-round3.log`](s4-round3.log)、[`s6.log`](s6.log)。

关键哈希核对（与既有收据一致）：S1 50k 画面 `14d291c3ed90bc3f` / 世界 `749182ba5e12d040`；S1 200k 画面 `c405258dbb22d4e3` / 世界 `1b48721164396680`；S2 初始 `7918e27c891574d5`、预热与末态 `d7fe20bac91574d5`；S3 暖态画面 `e3d4bea8181935aa`、世界 `237957b9916bf134` / `c48bae55116bf134` / `4e517021916bf134`；S4 脚本 `ddb35c3a8cba6fe5`、end `95151c3a8cba6fe5`；S6 终态 `ac57d14b6fbfaecc`。
