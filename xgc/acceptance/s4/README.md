# S4 Script City 收据

S4 夹具使用 10,000 个脚本实体、32 步预热和 240 步采样，在 Release、单线程、离线依赖下执行。门槛是宿主固定步 p99 不高于 6.7 ms，脚本阶段不高于 0.5 ms，首步加载不高于 200 ms。

## 复跑

```powershell
Set-Location xgc
$env:CARGO_INCREMENTAL = '0'
$env:RUST_TEST_THREADS = '1'
cargo test --locked --offline -j 2 --release -p xgc-host --test script_city script_city_batch_10k -- --ignored --nocapture --test-threads=1
```

## 2026-12-21 收据

本轮把稳定批次的成员注册从逐帧清空重建改为挂载建立和移除时增删，并为同一根字段的批写提供按行槽位。世界新增 Script 组件代际，纯批挂载在代际不变时跳过每帧实体挂载扫描。`batch:set_vec3(field, xs, ys, zs)` 为根 vec3 列提供数据导向写入，宿主保持一次 revision，并在 Transform.position 上直接写列。多个根字段或嵌套字段会回到原有有序事务表，输出键序保持不变。xgc-script 的批写单测覆盖快路径和回退路径。

五轮独立 Release 进程的新收据在 [`s4-candidate-20261221.json`](s4-candidate-20261221.json) 和 [`tmp/xgc-goal-1221/s4-candidate-20261221/`](../../tmp/xgc-goal-1221/s4-candidate-20261221/) 中。五轮中位 `host_step` p99 为 **3.194 ms**，`script_phase` p99 为 **3.151 ms**，首步加载中位 **28.494 ms**，稳态分配为 **92 次 / 1,575,360 B 每帧**，终态脚本哈希为 `ddb35c3a8cba6fe5`。固定步和加载预算通过，脚本 0.5 ms 子预算仍未通过。

本收据不把固定步子项写成 S4 整体通过。当前剩余成本主要是 Lua 数组生成、数组取值和批回调本身。不能通过改低预算、缩小实体数或改变计时范围解决。继续压缩需要把数据导向批 API 扩展到更少的 Lua 表边界，并补齐相同契约的通用字段覆盖。

旧版逐行批写的历史收据仍保留在本文件前一版引用中。新五轮日志的 SHA-256 已写入机读收据，便于逐轮复核。

## 2026-12-21 批写热路径优化复测

在保留同一 10,000 实体、32 步预热、240 步采样、脚本源码和终态判据的前提下，`try_apply_batch_vec3` 复用实体定位暂存。校验阶段只解析一次 `EntityKey + EntityMeta`，写入阶段直接复用定位结果并更新 dirty / revision。`batch:set_vec3` 的数组元素读取改用 Lua 数值转换入口，整数和浮点输入及错误信息保持不变。

优化后的单次 Release 复测为 `script_phase p50/p95/p99 = 2.286/2.395/2.623 ms`，`host_step p99 = 2.704 ms`，首步加载 `29.793 ms`，分配仍为 `87 次 / 1,575,168 B 每帧`，终态脚本哈希仍为 `ddb35c3a8cba6fe5`。该收据只证明优化有效，尚未替代五轮正式统计，也没有达到脚本阶段 0.5 ms 门槛。原始输出见 [`s4-batch-optimized-20261221.log`](evidence/s4-batch-optimized-20261221.log)，SHA-256 为 `1e8ab437cd5a39a6e50e00904325eb7b001d4cb15b3ddcfb7bb8c5b8864bc42c`。

## 2026-12-22 同 archetype 批写复测

`try_apply_batch_vec3` 在实体都属于同一 archetype 时把 Transform 列借用提升到整批，避免每行重复查列和 downcast。混合 archetype 仍走原有逐行路径，脏键顺序、revision 和失败校验保持不变。

同一夹具的单次 Release 复测为 `script_phase p50/p95/p99 = 2.178/2.261/2.325 ms`，`host_step p99 = 2.272 ms`，分配为 `87 次 / 1,575,168 B 每帧`，终态脚本哈希仍为 `ddb35c3a8cba6fe5`。该结果仍是单次复测，不能替代五轮正式统计，也没有达到 0.5 ms 门槛。原始输出见 [`s4-batch-homogeneous-20261222.log`](evidence/s4-batch-homogeneous-20261222.log)，SHA-256 为 `60d374b0ff609990518c1d7abecc8262f55554fd136764a5427fca9a922ae4fe`。

## 2026-12-22 同 archetype 五轮正式复测

使用当前源码、同一 10,000 实体夹具、Release、五个独立进程、32 步预热和 240 步采样。五轮 `host_step` p99 为 **2.309 / 2.424 / 2.479 / 2.366 / 2.544 ms**，中位 **2.424 ms**；`script_phase` p99 为 **2.500 / 2.420 / 2.336 / 2.444 / 2.552 ms**，中位 **2.444 ms**；首步加载中位 **28.283 ms**。五轮分配均为 **87 次 / 1,575,168 B 每帧**，终态脚本哈希均为 `ddb35c3a8cba6fe5`。固定步与加载子项通过，脚本阶段 **0.5 ms** 子预算仍未通过。原始日志见 [`s4-batch-formal-20261222.log`](evidence/s4-batch-formal-20261222.log)，SHA-256 为 `E197BDE56B80702E426911552AEDF3B425678CF7AFD9ED5007F80453AE30ED4D`。

## 2026-12-22 Lua 序列迭代优化复测

`batch:set_vec3` 对三组 Lua 数组改用 `sequence_values` 顺序读取，仍按成员数量逐项校验数字，缺项和非数字继续返回原错误。五轮 `host_step` p99 为 **2.525 / 2.432 / 2.271 / 2.340 / 2.374 ms**，中位 **2.374 ms**；`script_phase` p99 为 **2.397 / 2.296 / 2.278 / 2.497 / 2.296 ms**，中位 **2.296 ms**；首步加载中位 **29.154 ms**。五轮分配仍为 **87 次 / 1,575,168 B 每帧**，终态脚本哈希均为 `ddb35c3a8cba6fe5`。优化保持契约并有实测收益，脚本阶段 **0.5 ms** 子预算仍未通过。原始日志见 [`s4-batch-sequence-20261222.log`](evidence/s4-batch-sequence-20261222.log)，SHA-256 为 `04C4C597E3385EEB899B88BAC57C769214D681C9A0294E712891C008DBA4A63B`。

## 2026-12-22 脚本与宿主定向回归

在序列迭代优化后，按 `cargo test --manifest-path xgc/Cargo.toml --locked --offline -p xgc-script -p xgc-host --lib --tests -- --test-threads=1` 串行运行。xgc-host 与 xgc-script 的库测试和集成测试全部通过，输出中的真机基准保持 `ignored`，命令退出码为 0。原始输出见 [`s4-script-host-tests-20261222.log`](evidence/s4-script-host-tests-20261222.log)。

## 2026-12-22 整段 Lua 数组迭代五轮

在同一夹具与五轮口径下，紧凑数组改用 mlua 的 `Table::for_each_value`，把 Lua 锁与栈保护提升到整段读取。数组长度不等于成员数时仍回到 `sequence_values`，保留额外元素忽略、缺项和非数字错误语义。五轮 `host_step` p99 为 **2.197 / 3.239 / 3.622 / 2.112 / 2.110 ms**，中位 **2.197 ms**；`script_phase` p99 为 **3.059 / 2.309 / 2.203 / 1.986 / 2.072 ms**，中位 **2.203 ms**；首步加载中位 **29.145 ms**。五轮分配均为 **87 次 / 1,575,168 B 每帧**，终态脚本哈希均为 `ddb35c3a8cba6fe5`。固定步与加载子项通过，脚本阶段 **0.5 ms** 子预算仍未通过。原始输出见 [`s4-batch-for-each-20261222.log`](evidence/s4-batch-for-each-20261222.log)，原始正文 SHA-256 为 `0947B594CB831AB5ABD7FFFD4DB5E9D761D30F652CEA9A9E8DCA704A2CFC46AB`。 定向 xgc-script / xgc-host 库与集成回归随后串行通过，退出码 0，日志见 [`s4-script-host-tests-20261222-for-each.log`](evidence/s4-script-host-tests-20261222-for-each.log)。

## 2026-12-22 脚本阶段下界拆分

Release 下界诊断显示，10,000 实体的空批回调 p50 为 **0.072 ms**，逐行 `batch:entity` 迭代 p50 为 **1.336 ms**。同一临时探针把当前批脚本拆成每帧生成三个 Lua 数组与只调用 `batch:set_vec3` 两部分。每帧生成数组的 p50 为 **1.980 ms**，预先生成数组后的 `set_vec3` p50 为 **1.064 ms**，空批仍为 **0.072 ms**。数组构造约占 **0.916 ms**，宿主写回约占 **0.992 ms**，二者都高于 0.5 ms 子预算的剩余空间。完整输出见 [`s4-floor-probe-20261222.log`](evidence/s4-floor-probe-20261222.log)，SHA-256 `4525746280875B1B005122D72292AA6BC3956F7047DC1FC8288EBCAB675C2700`。

该拆分只用于确定优化边界，临时探针没有进入仓库。要达到 0.5 ms，需要一次性设计减少 Lua 表边界的数据导向 API，并补齐通用字段语义。本轮不改变脚本源码、实体规模、计时范围或预算，S4 继续开放。

## 2026-12-22 无表公式批写五轮收口

本轮保持 10,000 个实体、32 步预热、240 步采样、Release、单线程、终态哈希和预算不变。批模块新增 `batch:set_vec3_pattern` 与 `batch:set_vec3_formula`，公式的三轴分别支持 `constant`、`linear`、`modulo`。宿主直接在 Transform 列写入，批次实体定位按层级和脚本代际缓存。原有 `batch:set_vec3`、`row:set` 和公式后读取继续走相同的覆盖与失败回退语义。

五个独立进程的结果如下。

| 轮次 | `host_step` p99 | `script_phase` p99 | 首步加载 |
|---:|---:|---:|---:|
| 1 | 0.260 ms | 0.225 ms | 27.265 ms |
| 2 | 0.258 ms | 0.249 ms | 27.208 ms |
| 3 | 0.267 ms | 0.233 ms | 27.277 ms |
| 4 | 0.280 ms | 0.263 ms | 26.840 ms |
| 5 | 0.287 ms | 0.250 ms | 27.960 ms |

五轮均为 10,000 实体、272 步，终态脚本哈希均为 `ddb35c3a8cba6fe5`，分配计数均为 49 次 / 2,648 B 每帧。`script_batch` 8 项定向回归全部通过，其中一项覆盖公式写入后再做普通行写入的惰性物化回退。原始收据见 [`s4-formula-formal-20261222.log`](evidence/s4-formula-formal-20261222.log)，SHA-256 为 `7DA1F02963DA4AD53B426541ADF75A811BCCD3505EFD253B511115696B236CCF`。S4 的脚本、固定步和加载预算现已通过。

## 2026-12-26 带几何的中档复测

[五轮原始记录](evidence/geometry-20261226/)与[共同口径和复跑命令](../README.md#物理场与脚本城中档复测)。CPU 基准继续使用 10,000 个脚本实体与原有无表公式，32 步预热，240 步采样。加载从已有 WorldData 恢复到脚本首步完成。每帧分配仍为 49 次、2,648 B。

| 指标 | 五轮中位 | 范围 | 预算 |
|---|---:|---:|---:|
| 固定步 p99 | 0.258 ms | 0.244–0.269 ms | 6.7 ms |
| 脚本 p99 | 0.230 ms | 0.226–0.249 ms | 0.5 ms |
| 加载至首步 | 15.073 ms | 14.864–15.657 ms | 200 ms |
| GPU 两通道合计 p99 | 0.221184 ms | 0.219840–0.221856 ms | 4 ms |
| GPU 首尾跨度 p99 | 0.611008 ms | 0.574048–0.634208 ms | 诊断 |
| 纯宿主进程峰值工作集 | 28,663,808 B | 28,360,704–28,798,976 B | 1 GB |
| 工作集峰值加进程专用显存采样峰值 | 395,079,680 B | 394,993,664–395,567,104 B | 1 GB |

脚本输出的 X 为连续实体编号。为避免整批实体投影成亚像素细线，视图按 X 排成百列，以 Y 和 Z 的写入值决定方柱高度。全部 10,000 个实例送入绘制，每个实体的末态与修订号按脚本公式验证。末态世界哈希 `ddb35c3a8cba6fe5`，末帧 578,510 个像素异于背景，RGBA8 哈希 `c858ea998b7bda08`。专用显存每轮有 50–53 个非零读数，最大采样间隔 39 ms。该夹具的各项预算均通过。
