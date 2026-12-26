# XGC 割接验收参考（CUTOVER 门禁）

这个目录提供 showcase 的逐帧参考 `trace.txt` 和截图参考 `frame-<帧号>.png`。
2026-12-21 材质新增字段的轨迹参考更新与完整快照审计见 [showcase-trace-refresh/README.md](showcase-trace-refresh/README.md)。
[远岸接力](m2-course/README.md)提供三关输入记录及原生、整包播放器的游玩门禁。
M1 第 9 项独立执行 Agent 的干净回执与复跑工具见 [m1/README.md](m1/README.md)；
M3 普通预制体结构 Apply 见 [m3-apply/README.md](m3-apply/README.md)，真实鼠标 Gizmo 拖动与落盘验收见 [m3-mouse/README.md](m3-mouse/README.md)；
M6 独立真实项目与迁移/冻结/发布/回滚演练见 [m6-real/README.md](m6-real/README.md)，旧格式项目源见 [real-project/README.md](real-project/README.md)。
三个独立迁移示例的整包与实窗复验见 [m6-samples/README.md](m6-samples/README.md)，S5 流式基准证据见 [s5/README.md](s5/README.md)。
M4 场景装载失败回滚回归见 [m4-scene-failure/README.md](m4-scene-failure/README.md)。
2026-12-22 工作区库与集成测试收据见 [full-tests-20261222.log](full-tests-20261222.log)，234 个测试目标共 1,230 项通过、0 失败、37 项 ignored，退出码 0。
同日全工作区严格 Clippy 收据见 [clippy-20261222.log](clippy-20261222.log)，`-D warnings` 退出码 0。

在 `xgc/` 下迁移当前 showcase，再用仓库参考运行门禁：

```sh
cargo run -q -p xgc-cli -- migrate ../projects/XGame/Scenes/showcase.ron ../tmp/showcase.json
cargo run -q -p xgc-cli -- gate ../tmp/showcase.json ../projects/XGame acceptance
```

退出码：`0` 全部通过；`1` 有检查未过（门禁不通过）；`2` 用法 / IO / GPU 错误。

截图判定分两条线：

- **结构性（单通道 ≥8）始终按 `0.5%` 硬判**；
- **总差异默认阈值为 `2%`**。参考指纹与本机完整指纹一致、显式给出总差异阈值或加 `--strict-total` 时，超阈值判为失败。跨 GPU 或驱动版本时，整片 ±1 的舍入差会推高总差异比例，此时默认仅报告该比例。

`env.json` 记录**生成参考图**的 GPU、后端、驱动名称和版本信息。缺少驱动信息或指纹不一致时，总差异仅作诊断。`xgc gpu-env` 可探测 XGC 当前适配器，旧端截图的指纹由下方脚本从实际产图报告写入。

显式覆盖阈值：

```sh
cargo run -q -p xgc-cli -- gate ../tmp/showcase.json ../projects/XGame acceptance 1.5 0.4
```

`trace.txt` 的第 0 帧是「装载后、未步进」的状态；帧号必须从 0 连续递增，
否则门禁直接按配置错误退出（空目录也不能算通过）。

## 在验收机重生成截图

在仓库根目录执行以下命令，指定一个尚不存在的输出目录：

```powershell
powershell -File tools/regenerate-xgc-acceptance.ps1 -OutDir tmp/xgc-acceptance-local
```

脚本迁移当前 showcase 场景、用旧引擎渲染第 1、150、200、300 帧（1280×720），从四次截图报告确认并记录实际适配器。随后使用仓库里的 `trace.txt` 和 `xgc gate --strict-total` 校验。门禁通过后才发布 `showcase.json`、`trace.txt`、`env.json` 和四张 PNG。换机器、GPU 或驱动后，在新目录重跑。

状态轨迹确实发生预期变更时，先用 `xgc trace <世界.json> 150 <资产根>` 生成候选轨迹，核对变化后随代码提交更新 `trace.txt`。

可用这条命令复查本机生成的参考：

```powershell
cargo run --locked --manifest-path xgc/Cargo.toml -p xgc-cli -- gate tmp/xgc-acceptance-local/showcase.json projects/XGame tmp/xgc-acceptance-local --strict-total
```

## 为什么不在 CI 跑这整条

截图判定要建 wgpu 设备，hosted runner 没有显卡。CI 只跑 `cargo test -p xgc-cli`
里的 `tests/gate.rs`（用 `trace` 参考做通过 / 不通过 / 配置错误三条断言，不碰 GPU）；
完整门禁在带显卡的验收机上本地跑。

## 物理场与脚本城中档复测

[S2 物理场](s2/README.md#2026-12-26-带几何的中档复测)和 [S4 脚本城](s4/README.md#2026-12-26-带几何的中档复测)共用[五轮采集和复核脚本](systems.py)。在 `xgc/` 目录执行，采集要求 Windows、PowerShell 7、已缓存的 Cargo 依赖、支持时间戳的硬件显卡与 WDDM 进程计数器。不要并行编译或计量其他程序。采集目录必须尚未创建，进程失败时保留现场。

```powershell
python -B -X utf8 acceptance/systems.py --capture ../tmp/systems-mid
python -B -X utf8 acceptance/systems.py ../tmp/systems-mid
python -B -X utf8 acceptance/systems.py
```

最后一行在托管 CI 上复核仓库收据。前两行供验收机生成与复查新结果。每轮三个 CPU 测试、两个 GPU 测试，另起两个进程监测内存。每个指标取五轮 p99 中位，加载取五轮单次耗时的中位，内存按五轮最大值判定。每轮须有唯一成功结果，工作量、末态哈希、分位顺序和适配器均须一致。同一夹具的十次 GPU 运行逐次核对画面哈希。另有[故障注入回归](test_systems.py)验证缺测、画面不一致、无效采样和预算超限。

原 CPU 场景保留无网格的运行方式。[离屏测量](../crates/xgc-host/tests/system_gpu.rs)逐步读取同一套夹具的运行结果，独立构造只用于绘制的视图。使用 1920×1080、1× MSAA、环境光，每帧一次实例化绘制，自带清屏，随后做色调映射。设备时间戳分别统计两个通道，相加作为 GPU 预算值，另列从首个通道开始到末通道结束的跨度。两项均排除 CPU 组装、读回和窗口呈现。世界哈希与覆盖像素同时校验，避免空场景计时。

内存探针在计时之外运行。[进程内计数](../tests/support/process_memory.rs)直接读取 Windows 自进程峰值工作集。[外部轮询](measure-memory.ps1)按 PID 汇总同一时刻各适配器的专用显存并观测工作集到进程结束。两项各自取峰后相加，以十进制 1 GB 判定。专用显存仅代表采样峰值，间隔内的瞬时尖峰无法排除。

2026-12-26 本机使用 i7-10700、RTX 2060、驱动 610.88、Vulkan、Rust 1.98.1 MSVC Release。早期自动采集第二轮的 Windows PowerShell 工作集子进程在 `clr.dll` 中异常退出。脱离解释器搜索路径可复现工作集缺失。S1 至 S6 共用原 S6 的进程内查询后重新完成整组采集，归档只用修复后的一组。
