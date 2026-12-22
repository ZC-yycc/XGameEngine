# 仿真热路径分配复核

固定夹具为 200 个速度实体和 10 个动态刚体，预热 8 步，量测 60 步。按线程计数，重复执行的
仿真步与世界哈希受断言约束。原 720 次上限保留；新增精确归因门禁。

| 分配来源 | 次数 / 字节 | 证据 |
|---|---:|---|
| 原回放 `Trace.frames` 扩容 | 4 / 7,680 | [XGC 原实现复测红灯](trace-unreserved-red.log)，无刚体夹具也触发相应 4 次分配 |
| Rapier 0.22.0 每步临时 Vec | 360 / 26,880 | 稳态每步 6 次 / 448 B，`NarrowPhase::select_active_contacts` 和 `RigidBodyColliders::update_positions` |
| 第 58 / 64 步 Rapier 宽相区域及代理创建 | 74 / 10,864 | Multi-SAP 内部一次性成本 |

原始抓栈和隔离试验（2026-12-18）保存在验收机 `tmp/xgc-m2-s1/t15-trace2.log`，SHA-256
`f532c0138bec7bb542c4297fecde8a73971bb679f6e6843a8d3db10729d4ad10`，以及同目录
`task15-report.md`。两个稳态临时 Vec 在 Rapier 0.22.0 的 `PhysicsPipeline::step` 调用内部分配并
释放，公开 API 没有传入可复用缓冲的入口。

初始候选在构造 `Simulation` 时立刻预留 1024 帧，新断言发现只通过 `advance_with` 运行的宿主
也会分配 32 KiB（[实跑容量红灯](eager-capacity-red.log)）。现把预留推迟至首次真正写回放；不记录
trace 的宿主继续使用零容量 `Vec`，超过 1024 条的回放按原规则增长。

目标是去掉 XGC 自有层的 4 次分配；完整仿真仍有 434 次 / 37,744 B 上游残量，且 GPU、脚本运行时
及音频全帧不在此夹具的量测范围内，因此完整整帧零分配门槛仍开放。

2026-12-21 [Debug](lazy-debug.log) 与 [Release](lazy-release.log) 复验各为 `steady_state`
8 通过 / 1 忽略、`hash_allocation` 3 通过。无刚体 200 实体的 `step` 量测为 0/0，完整世界
`step` 与 `advance_with` 均为 434 次 / 37,744 B，且 `advance_with` 的回放缓冲容量为 0。

2026-12-22 以当前工作区再次执行 Release `steady_state`（`--include-ignored`、单线程、离线锁定）。
9 项全部通过，其中基础世界、刚体睡眠稳态和 UI 60 帧均为 0 次 / 0 B；运动学父链保持已知的
180 次 / 5,760 B 正向分配。600 帧吞吐为 13.7026 ms（0.023 ms/帧）。完整整帧和持续运动
的 Rapier 上游残量未改变，因此本收据只补充本机 Release 复跑，不关闭完整 G4 或 XG-Bench。
原始日志为 [steady-state-release-current-20261222.log](steady-state-release-current-20261222.log)，
SHA-256 `9936BA51E7EAA2951190579B572540ABB771C270DDB8C4E81A8FD3ECFC202263`。
