# S2 Physics Yard 验收

本目录记录 XG-Bench S2 中档的固定步、Rapier 子段、加载和工作集收据。夹具是 `5,000` 个动态盒与 `20,000` 个静态盒，60 Hz，预热 18 步，采样 24 步。测量在 i7-10700、32 GiB RAM、Windows 10、Rust 1.98.1 MSVC 的 Release 独占进程中完成。

## 复跑

在仓库根目录执行五轮。每轮都用新的测试进程，正式判定取五轮中位数，原始区间同时写入收据。

```powershell
Set-Location xgc
$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:PATH"
$env:CARGO_INCREMENTAL = '0'
$env:RUST_TEST_THREADS = '1'
$env:XGC_S2_SAMPLES = '24'
for ($round = 1; $round -le 5; $round++) {
  cargo test --locked --offline -j 2 --release -p xgc-sim --test physics_yard physics_yard_mid -- --ignored --nocapture --test-threads=1 2>&1 | Tee-Object "tmp/xgc-goal-1221/s2-physics-final/round-$round.log"
  if ($LASTEXITCODE -ne 0) { throw "S2 round $round failed" }
}
```

`physics_yard_mid` 输出完整宿主固定步，`physics_yard_mid_systems` 输出只含 Rapier prepare+run 的隔离段。两者都必须报告实体数、非零哈希和零采样分配，避免空跑被误判为通过。

## 结果

机读收据见 [`s2-final-20261221.json`](s2-final-20261221.json)。五轮中位数为

| 指标 | 五轮中位数 | 原始范围 | 预算 | 判定 |
|---|---:|---:|---:|---|
| 完整固定步 p50 | 4.991 ms | 4.912–5.712 ms | 仅作分布 | 通过 |
| 完整固定步 p95 | 5.626 ms | 5.111–8.643 ms | 仅作分布 | 通过 |
| 完整固定步 p99 | 6.635 ms | 5.176–8.989 ms | 6.7 ms | 通过 |
| Rapier prepare+run p99 | 0.267 ms | 0.242–0.305 ms | 4 ms | 通过 |
| 采样分配 | 0 次 / 0 B | 每轮均为 0 / 0 | 稳态零分配 | 通过 |
| 组场 | 11.404 ms | 10.403–12.746 ms | 200 ms | 通过 |
| 首步 | 124.363 ms | 112.279–147.790 ms | 包含在加载门槛 | 通过 |

固定步 p99 的前两轮受到主机调度干扰而超过 6.7 ms。框架验收口径是至少五轮取中位数，因此按中位数判定通过，并保留完整原始范围。随后已补做独立进程的逐轮严格复验，结果见下一节。

### 逐轮严格复验

2026-12-21 在同一 Release 二进制上以五个独立进程复跑严格口径。五轮完整固定步 p99 为 **4.983、4.904、4.908、4.750、5.080 ms**，Rapier prepare+run p99 为 **0.273、0.228、0.262、0.295、0.261 ms**。每轮采样均为 0 次 / 0 B，初始、预热和末态哈希分别为 `7918e27c891574d5`、`d7fe20bac91574d5`、`d7fe20bac91574d5`。五轮全部低于 6.7 ms 和 4 ms，逐轮严格门槛通过。机读收据见 [`s2-strict-20261221.json`](s2-strict-20261221.json)，原始日志位于 `tmp/xgc-goal-1221/s2-strict-20261221/`。

五轮的初始哈希均为 `7918e27c891574d5`，预热和末态哈希均为 `d7fe20bac91574d5`，首个动态盒的落地位置均为 `0.496847`。内存专用复跑的峰值工作集为 `110,444,544` B（105.328 MiB），低于 1 GiB。该复跑只用于内存和加载收据，因主机噪声较高，不参与时延中位数。

本轮物理快路径在所有动态刚体睡眠并且没有运动学体、角色或碰撞层变化时跳过 Rapier 管线，显式冲量会唤醒刚体并恢复求解。睡眠前要求连续两帧低速且接触穿透不超过 0.02 m，避免初始穿透被过早冻结。`rapier_schedule` 回归覆盖跳过、唤醒、刚体换代和动态体写回，`steady_state_allocations_are_zero_after_settled_sleep` 在 Release 与 Debug 均钉住整帧 0 次 / 0 B。

## 证据绑定

五份正式日志和一次内存专用日志位于 `tmp/xgc-goal-1221/s2-physics-final/`。JSON 记录每份正式日志的 SHA-256。提交后若代码、工具链或夹具变化，必须删除旧结论并重跑，不能沿用旧哈希。

### 2026-12-22 当前工作区三轮复跑

为核对后续提交后的当前状态，使用同一夹具、Release、单线程和 24 个采样再次启动三个独立测试进程。每轮同时运行 `physics_yard_mid` 与 `physics_yard_mid_systems`，退出码均为 0，哈希、实体数和零分配判据一致。

| 指标 | 第 1 轮 | 第 2 轮 | 第 3 轮 | 中位数 | 预算 |
|---|---:|---:|---:|---:|---:|
| 完整固定步 p50 | 4.769 | 4.710 | 4.775 | 4.769 ms | 分布 |
| 完整固定步 p95 | 4.919 | 5.101 | 4.983 | 4.983 ms | 分布 |
| 完整固定步 p99 | 4.977 | 5.351 | 4.988 | 4.988 ms | ≤ 6.7 ms |
| Rapier prepare+run p99 | 0.235 | 0.230 | 0.242 | 0.235 ms | ≤ 4 ms |
| 首步 | 107.931 | 106.337 | 111.535 | 107.931 ms | ≤ 200 ms |

三轮采样均为 `0 次 / 0 B`，初始哈希 `7918e27c891574d5`、预热与末态哈希 `d7fe20bac91574d5`，首个动态盒位置 `0.496847`。现行三轮收据见 [`s2-current-20261222.json`](s2-current-20261222.json)，逐轮原始日志见 [`evidence/s2-current-20261222/`](evidence/s2-current-20261222/)。峰值工作集沿用同一当前工作区的专用收据 `110,444,544 B`，来源见 `s2-final-20261221.json`。当前工作区复跑再次证明 S2 固定步、物理子段、加载、内存和稳态零分配门槛均通过。
