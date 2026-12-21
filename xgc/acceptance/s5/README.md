# S5 流式遍历复验

## 2026-12-21 最终实现，五对 AB/BA

最终实现仍使用单后台 worker，预取队列深度为 2。RGBA8 解码缓冲恰好等长时直接移交给
贴图，省去一份完整像素拷贝。等待队列第二条结果时，先收到的第一条成功结果在交给
调用方之前仍占在飞名额，避免同帧两个模型可见时重复同步解码和上传。该分支的 GPU
回归在修正队列记账前实跑失败，修正后通过，见 [红灯](prefetch-red.log) / [绿灯](prefetch-green.log)。
[RGB8/RGBA8 解码](png-tests.log) 2 条及 [缓存](cache-tests.log) 13 条回归也全部通过。

在 i7-10700 / RTX 2060（610.88、Vulkan）/ Windows 平衡电源方案，1280×720 单采样离屏
渲染。以第二轮冻结的深度 1 二进制 `4a9a30b9…` 为 A、最终深度 2 二进制 `deef1962…`
为 B，最终二进制包含本轮 `xgc-sim` 的回放缓冲懒预留修改。先预热 2,148,041,728 B 的
真实夹具，然后独占测试窗口按 AB、BA、AB、BA、AB 执行五对。每轮固定步入口到提交返回
独立统计，测量前均确认无 cargo / rustc / link 进程。[运行记录及二进制 SHA-256](final-rounds.log) ·
[最终相关源码工作树字节 SHA-256](final-sources.sha256)

| 对次 | 深度 1 p99 / 超 4 ms 步数 | 最终深度 2 p99 / 超 4 ms 步数 | 最终峰值工作集 |
|---:|---:|---:|---:|
| 1 | 5.2985 ms / 145 | 2.7651 ms / 6 | 844,824,576 B |
| 2 | 5.0799 ms / 138 | 2.9051 ms / 5 | 789,565,440 B |
| 3 | 5.2599 ms / 150 | 2.7261 ms / 5 | 787,464,192 B |
| 4 | 5.0295 ms / 116 | 2.6114 ms / 6 | 789,991,424 B |
| 5 | 5.2005 ms / 134 | 2.9371 ms / 5 | 804,347,904 B |

五对 p99 中位 **5.2005 → 2.7651 ms（−46.8%）**，最终 5/5 轮均小于 4 ms，超 4 ms
步数均小于 36，每轮工作集峰值 0.733–0.787 GiB，远低于 2 GB 预算。双方每轮最多 31 个
CPU 模型和 31 个 GPU 网格常驻，最终五轮测试进程均正常退出，无 OOM。遍历墙钟中位
5,494.941 → 5,025.890 ms。测试线程分配请求中位 611,022 次 / 267,981,200 B →
586,607 次 / 265,008,860 B。没有改验收阈值。

10/10 轮逐步核验共 36,000 行，实际绘制每轮 2,830 帧，128 种颜色，逐帧可见区、phase、
draws、camera_x 和 RGBA8 画面探针一致，终态世界与整帧 RGBA8 哈希分别为
`10a0d1abf5619588`、`b4f069535f7d1645`，首区回访整图与首次一致，测试内无头终态也一致。
每轮压缩原始帧表和摘要位于 `rounds-final/`，摘要 SHA-256 与解压字节一一核对。
[正式复验回执](verify-final.log)

```powershell
python -X utf8 xgc/acceptance/s5/verify.py --summaries xgc/acceptance/s5/rounds-final
python -X utf8 xgc/acceptance/s5/verify-gpu.py <无头运行目录>
python -X utf8 xgc/acceptance/s5/verify-gpu.py <窗口运行目录> --window
```

S5 的 CPU 卡顿和进程内存出口达到既定预算。2026-12-21 在同一 RTX 2060 / Vulkan
验收机用最终 Release 测了 3,600 步的 GPU pass 和真实窗口 present。无头 pass 总和
p99 = 0.094208 ms，窗口 pass 总和 p99 = 2.652768 ms，均低于 11 ms GPU 预算。窗口
客户区为 1280×720，3,600 帧全部成功取帧和 `present()`，`present_ns` p99 = 0.1939 ms，
帧尾间隔 p99 = 20.5239 ms，固定 60 Hz 下的 FIFO 等待单独记录。无头 / 窗口峰值工作集
分别为 804,302,848 B / 855,904,256 B，画面和终态哈希保持不变。清屏 pass 也纳入时间戳，
离开所有 LOD 分区的帧不会漏记 GPU 工作。[机读证据](gpu-final-20261221.json)，
复跑器为 `verify-gpu.py`。

## 2026-12-18 预取稳定化原始样本

同一台 Windows / RTX 2060 验收机，先预热 2,148,041,728 B 资产的文件缓存，随后使用
同一个 Release 二进制（`streaming-m5-ab-r1.exe`）连续独立执行 8 轮。末尾另跑 1 轮旧的全驻留实现作为对照。
这组是稳定性复跑，不是五对 AB/BA 对照。每轮由生产 `ScriptedRunner` 和 `Renderer` 离屏渲染 3,600 步。

- 新实现 8 轮的 `step_to_submit` p99 为 3.2818–3.5773 ms，每轮超 4 ms 为 7–17 步，
  峰值工作集为 787,984,384–804,499,456 B。8 轮测试进程退出码均为 0。
- 旧全驻留实现 p99 为 20.5225 ms，130 步超 4 ms，峰值工作集 2,415,104,000 B。
- 9 轮逐步核验共 32,400 行，所有画面探针、可见区、绘制与回放哈希一致，最终世界与
  RGBA8 哈希分别为 `10a0d1abf5619588` 和 `b4f069535f7d1645`。

原始日志 `ab-rounds.log` 保留当时批处理的 `verify_frames exit=1` 记录。使用原生 Python
路径重新调用未修改的原 `verify_frames.py`，9 轮均返回 0。之后又用本目录的
`verify.py` 从每轮原始 `frames.tsv` 复算 p99、超限数、分区序列和像素探针，并校验
SHA-256 与 `rounds/` 摘要完全匹配。逐轮 gzip 帧表保存在 `rounds/*.frames.tsv.gz`，
解压后的字节与摘要中的 SHA-256 一致。这里的 `verify.log` 是从随库帧表复算的记录。

```powershell
python xgc/acceptance/s5/verify.py
```

原始帧表、完整主机/GPU 采样与二进制另留在验收机 `tmp/xgc-m5-s5/results/` 和
`tmp/xgc-m5-s5/bin/`，也可向 `verify.py` 传入原始结果目录。复验口径仍为固定步入口至提交返回。
GPU 时间戳及实际窗口 present 卡顿由其他出口验收。
