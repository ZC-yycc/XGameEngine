# S6 Editor City 收据

本收据使用生产 `EditorState`、egui 控件和真实 `Renderer` 打开 50,000 个实体、49,949 条父子关系、2,000 个绘制项的项目。Release、单线程、RTX 2060 Vulkan、800×450 离屏视口、4× MSAA，并启用设备时间戳。

## 复跑

```powershell
Set-Location xgc
$env:CARGO_INCREMENTAL = '0'
$env:RUST_TEST_THREADS = '1'
$env:XGC_S6_GPU_TIMESTAMPS = '1'
cargo test --locked --offline --release -j 2 -p xgc-editor --lib -- app::editor_city_tests::editor_city_50k --exact --ignored --nocapture --test-threads=1
```

原始日志为 [`tmp/xgc-goal-1221/s6-final.log`](../../tmp/xgc-goal-1221/s6-final.log)，SHA-256 为 `7bde7c94c97652b2bc5ebd967d9f72a32853a21a8cb43cf7521fed6d1688368a`。

## 中位收据

| 区间 | p50 / p95 / p99 ms | 门槛 |
|---|---:|---:|
| 项目暖缓存打开 | 280.779 / 283.531 / 283.531 | ≤ 500 ms |
| 空闲 UI CPU | 0.279 / 0.319 / 0.325 | ≤ 8 ms |
| 层级选择 CPU | 0.301 / 0.425 / 0.425 | ≤ 8 ms |
| Inspector 编辑 CPU | 0.307 / 0.325 / 0.325 | ≤ 8 ms |
| Undo CPU | 0.313 / 0.329 / 0.329 | ≤ 8 ms |
| Redo CPU | 0.312 / 0.336 / 0.336 | ≤ 8 ms |
| 视口 CPU 提交 | 1.942 / 2.039 / 2.212 | ≤ 8 ms |
| 视口提交到队列完成 | 1.969 / 2.125 / 2.235 | — |
| GPU 七个 pass 合计 | 0.197 / 0.205 / 0.205 | ≤ 4 ms |
| GPU 首个 pass 到最后结束 | 0.380 / 0.395 / 0.395 | ≤ 4 ms |

项目哈希为 `ac57d14b6fbfaecc`，视口覆盖像素为 52,493，统计为 2,000 次绘制、1 个主通道 draw、4 个方向光阴影 pass。进程峰值工作集为 `404,393,984` B，低于 1 GiB。暖态项目打开、五类 UI 操作和离屏 GPU 时间戳均通过 S6 §13.2 预算。

2026-12-22 用 Release 独立进程复跑项目打开子项，5 次暖缓存打开 p50 / p95 / p99 为 **291.726 / 305.555 / 305.555 ms**，仍低于 500 ms。场景实体数 50,000、父子关系 49,949、场景文件 75,489,520 B、世界哈希 `ac57d14b6fbfaecc` 保持一致。该轮仅复测项目打开，不替代本收据的 UI 与 GPU 时间戳收据。原始日志和 SHA-256 见 [`s6-project-open-release-20261222-rerun.log`](s6-project-open-release-20261222-rerun.log) 与 `606B7F5EB61E10583CC43BE79E87956E509357176D24FD0C79B5098257CFD0B3`。

## 边界

本次夹具没有测量根窗口交换链的实际显示时刻。日志明确记为 `egui_gpu_compositor=unmeasured` 和 `native_surface=unmeasured`。这不影响离屏 S6 CPU、GPU、内存和加载预算结论，但原生窗口合成仍按独立门槛保留证据。
