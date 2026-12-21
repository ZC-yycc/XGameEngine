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

本轮把稳定批次的成员注册从逐帧清空重建改为挂载建立和移除时增删，并为同一根字段的批写提供按行槽位。多个根字段或嵌套字段会回到原有有序事务表，输出键序保持不变。xgc-script 的批写单测覆盖快路径和回退路径。

Release 收据的 `host_step` p50 / p95 / p99 为 **22.446 / 30.727 / 36.983 ms**，`script_phase` p50 / p95 / p99 为 **23.593 / 39.100 / 46.515 ms**。首步加载为 **44.305 ms**，低于 200 ms。稳态 30 帧统计为 **1,202,798 次 / 177,143,100 B**，终态脚本哈希为 `ddb35c3a8cba6fe5`。

CPU 与脚本预算仍未达，收据只关闭了成员重复重建和同根字段的事务节点优化，不把优化后的失败数字写成 S4 通过。当前瓶颈仍在 Lua 每行 `entity():set()` 跨边界调用与值转换，继续压缩需要新的数据导向批 API 设计，不能通过改低预算或缩小实体数解决。

原始日志见 [`tmp/xgc-goal-1221/s4-batch-fast/final.log`](../../tmp/xgc-goal-1221/s4-batch-fast/final.log)，SHA-256 为 `d4d365cf3a185bf1db0ce7c4e8e46b1b84b91092f7313aa8fa49cde972e42311`。
