# M0 快档性能回归

[工作流](../../.github/workflows/xgc.yml)在 PR 比较目标分支提交与合并结果，在 master 推送时比较推送前后的提交。手动运行和第一次创建分支时没有前一提交，保留单元测试与吞吐日志。工作流仍固定使用 Rust 1.95.0。托管机不执行 GPU 采样。

[比较脚本](gate.py)先在两个独立工作区完成 Release 构建，从 Cargo 返回值取测试程序。每项基准跑五对独立进程，奇数轮先基线，偶数轮先候选。每进程沿用两次预热与九次采样，并检查唯一成功结果、工作量、样本数、最小值、最大值和中位数。取每对候选与基线中位耗时之比，再对五个比值取中位。超过 1.05 时对调顺序追加五对，复测仍超过 1.05 时作业失败。未执行测试、测试失败或两套构建实际共用一个可执行文件也会报错。

| 项目 | 已校准的本机目标 | 负载校验 |
|---|---:|---|
| [query_1m_reads](../crates/xgc-world/tests/m0_bench.rs) | 1 ms | 一百万次访问与字段总和 |
| [transform_100k](../crates/xgc-sim/tests/m0_bench.rs) | 2 ms | 十万实体、16 层深度，逐轮改根位置后校验每个节点 |
| [schema_export](../crates/xgc-xtask/tests/m0_bench.rs) | 50 ms | 实际注册表类型数、字段和 JSON 内容 |

本机绝对目标见[设计 §13](../../Docs/引擎框架设计.md)。CI 仅用同一机器上的配对变化判回归。报告写在 `bench/results/<候选提交>.json`，包含实际提交号、编译器、各轮原始纳秒数与复测结论。工作流保留报告供下载，包括因持续退化而失败的结果。中档显卡场景、其他微基准与发布档仍需另验。

## 本机复跑

在 `xgc/` 执行。将 `--base` 指向同机另一份已检出的 XGC 工作区，保持两边各自的默认目标目录。为便于归因，使用干净检出，勿并行运行其他基准。

```powershell
python -B -X utf8 bench/test_gate.py
$env:CARGO_INCREMENTAL = '0'
$env:CARGO_NET_OFFLINE = 'true'
python -B -X utf8 bench/gate.py --base ../../baseline/xgc
```

2026-12-26 本机试跑 `bce3f3d` 与 `118bb63`，Rust 1.98.1，三项配对中位变化依次为 −0.06%、−1.69%、−3.65%，均处于噪声范围。[原始记录](evidence/118bb63.json)与 CI 分开保存。
