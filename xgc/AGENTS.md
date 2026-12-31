# XGC 开发入口

> **体裁为工作区开发指南。** 先看[仓库约定](../AGENTS.md)和[使用入口](README.md)。本文保留跨模块约束，用任务表定位实现和测试。

## 编辑器与运行时的实现和验收

执行[仓库级 Editor 与 Runtime 边界](../AGENTS.md#编辑器与游戏运行时边界硬规则)。改动横跨两侧时，先查清入口、状态所有者和写入位置。

- `xgc-editor` 控制 Play、暂停、单步、停止与调试。游戏 UI 的绘制、输入、草稿和玩家偏好归游戏运行时所有。禁止在编辑器新建玩家设置窗口、复制一份菜单或用玩家菜单草稿拦截停止、换工程和退出。
- 运行时可复用输入、渲染、语言和持久化等底层逻辑。独立游戏必须能脱离编辑器使用，运行时不得依赖编辑器模块或编辑器窗口状态。编辑器个人偏好、工程默认值、试玩数据和正式玩家数据各自隔离。
- 分别验收编辑器与独立游戏。检查编辑态及 Play 时的工具栏、Window 菜单、布局恢复、焦点和停止恢复。玩家功能从游戏内实际操作，检查生效、保存、重开、取消及失败恢复，核对工程与其他用途的数据未被改写。

## 并行开发的模块分工

先执行[双 Goal 约定](../AGENTS.md#引擎核心与编辑器并行开发)。下表按职责限定写入范围，读取、调用公开接口和本树回归不受限制。未列的共用代码由现有模块负责人处理，不能因为调用方位于编辑器就自行接管。

| 范围 | 默认写入方 | 交接与验证 |
|---|---|---|
| `xgc-base`、`xgc-world`、`xgc-sim`、`xgc-render`、`xgc-asset`、`xgc-store`、`xgc-script`、`xgc-audio`、`xgc-player` | Core | Core 保证编辑命令、纹理共享、场景和包读取、输入及模拟语义。Editor 通过已有接口消费。需要改 API 时由 Core 提供可验证的原子变更 |
| `xgc-editor`、规划中的 `xgc-ui`、编辑器面板和 M3 鼠标脚本 | Editor | Editor 负责控件树、工作区、属性绑定、截图、视口合成和编辑器工具。不得把 UI 依赖带到游戏运行时或给世界增加编辑器控件 |
| `xgc-reflect`、`xgc-reflect-derive` | Core | Editor 先用普通属性结构和现有宏验证。共享注册或派生确需通用化，由 Core 在独立提交完成，或按明确交接由 Editor 单方修改。两侧复验 schema、字段路径、方法权限与状态哈希 |
| `xgc-host` 和输入、声音、存档、窗口事件 | Core | Editor 将编辑器专有逻辑迁入自身。UI08、UI15、UI24–26 需要改宿主特性、输入、字形和 Windows 测试的部分先交接给 Editor 并随完整替换提交。Core 继续负责与之无关的宿主实现。不得提前从主线移除旧编辑器仍使用的接口 |
| `xgc-agent`、`xgc-cli`、示例插件、发布脚本、S1–S5 | Core | 保护外部契约、运行时工作量和基准。S5 的旧 UI 合成探针仅在 UI24 经交接由 Editor 替换，保留原有负例和画面判据 |
| S6、`acceptance/editor.py` 和编辑器实窗操作 | Editor | 共用的 `window.py`、`test_window.py` 和 M3 写回测试按接口分工，涉及玩家、宿主或协议的变更由 Core 核对 |
| 工作区清单、两个锁文件、`xgc-xtask`、CI、共享验收脚本 | Core 维护主线，交付方负责本分支的必需变更 | 按功能块错开。Editor 在迁移分支登记 UI 成员及门禁、清除旧依赖，不能先在主线删除补丁。同步时保留双方清单意图，独立检查工作区和插件，复跑依赖规则 |

## 同机验证互斥

两个 Goal 在同一仓库的关联工作树中运行耗资源命令时，使用下面的 PowerShell 7 函数。共享路径从 Git 公共目录推导，唯一共写位置为主工作树忽略的 `outputs/XGC-GoalLocks/`。先取负载锁再取窗口锁，打开失败就退出本次尝试，稍后重试。锁由文件句柄持有，进程退出自动释放，不能按文件是否存在判断占用或删除文件抢占。没有使用该函数的进程不会被拦截，测量前仍须检查整机负载。不同 clone、机器或受限目录无法共用锁时，先约定独占时段或换验收机。

```powershell
function Invoke-XgcGoalCheck {
    param(
        [Parameter(Mandatory)][ValidateSet('Cpu','Window','Measure')][string]$Mode,
        [Parameter(Mandatory)][scriptblock]$Action
    )
    $common = git rev-parse --path-format=absolute --git-common-dir
    if ($LASTEXITCODE -ne 0 -or !$common) { throw '无法确认共享 Git 目录' }
    $dir = Join-Path (Split-Path -Parent $common) 'outputs/XGC-GoalLocks'
    [void][IO.Directory]::CreateDirectory($dir)
    $share = if ($Mode -eq 'Measure') { [IO.FileShare]::None } else { [IO.FileShare]::Read }
    $loadLock = $windowLock = $null
    try {
        $loadLock = [IO.File]::Open((Join-Path $dir 'load.lock'), 'OpenOrCreate', 'Read', $share)
        if ($Mode -ne 'Cpu') {
            $windowLock = [IO.File]::Open((Join-Path $dir 'window.lock'), 'OpenOrCreate', 'Read', 'None')
        }
        & $Action
    } finally {
        if ($windowLock) { $windowLock.Dispose() }
        if ($loadLock) { $loadLock.Dispose() }
    }
}
```

在自己的树内用 `Invoke-XgcGoalCheck Cpu { cargo check --manifest-path xgc/Cargo.toml --locked --workspace --all-targets; if ($LASTEXITCODE) { throw 'cargo check 失败' } }` 包住普通构建。包含 GPU 的全量测试、实窗和自动输入选 `Window`，正式采集选 `Measure`。一次验证选最严格的模式并等待所有子进程退出，不嵌套、不启动脱离锁的后台测量，逐条检查退出码。发现路径或权限错误先修正环境，不能当成另一方占用或验收通过。

## 按任务查源码

从下表选取相关模块。每页列出可点击的源码、测试入口和一条针对性命令。路径以 `xgc/` 为基准。跨模块修改先核对[依赖规则](crates/xgc-xtask/src/main.rs)与[运行流程](../FLOW.md)。

| 任务 | 源码和测试 |
|---|---|
| 组件定义、实体身份和编辑命令 | [世界与反射](docs/modules/世界与反射.md) |
| 工程读写、预制体、打包与播放器 | [项目与发布](docs/modules/项目与发布.md) |
| 工作区、视口、属性与撤销 | [编辑器](docs/modules/编辑器.md) |
| 调度、动画、输入、音频与物理 | [模拟与物理](docs/modules/模拟与物理.md) |
| Lua 绑定、UI 和宿主回归 | [脚本与界面](docs/modules/脚本与界面.md) |
| 视口、材质、光照与渲染通道 | [渲染管线](docs/modules/渲染管线.md) |
| 模型加载、预取、蒙皮与根运动 | [模型与动画](docs/modules/模型与动画.md) |
| CLI、MCP、协议、架构与 CI | [命令与自动化](docs/modules/命令与自动化.md) |

## 运行检查

[工作区检查](README.md#开发自检)从 `xgc/` 执行，[完整门禁](../AGENTS.md#常用命令)从仓库根执行。依赖不全时去掉 `--offline`。GPU 集成测试必须设置 `RUST_TEST_THREADS=1`，并行建两个无头 GPU 设备会死锁。工具链以 [CI](../.github/workflows/xgc.yml) 为准。托管运行器执行 CPU 回归，GPU 集成与实窗测量须在带显卡的验收机单独完成。

核心 crate 默认 `#![deny(unsafe_code)]`，新增 unsafe 必须说明调用窗口。热路径先保证正确，性能数字须有同机基准，按[验证约定](../Docs/决策记录.md#验证与测量)记录。

## 世界、调度与身份

- 一个组件一个稳定 `ComponentId`；注册表按 ID 排序输出，schema 必须确定性。
- **新增内建组件只登记一次**：`crates/xgc-world/src/registry.rs` 的 `builtin_components!` 同时生成反射目录和 World 工厂注册。`crates/xgc-world/tests/schema.rs` 验证每个 schema 缺省值都能构造实际组件。
- `EntityId` 是持久身份，`EntityKey` 是运行时句柄；句柄复用必须换 generation。
- `Replace` 会销毁并重建实体行，**旧 EntityKey 失效**，按 ID 重取句柄。
- archetype 的每一行列长度必须相等；`despawn` 用 `swap_remove` 并修正被搬实体行号。
- `World::spawn` 只接受元组 `Bundle`；重复组件在 debug 断言里拒绝。
- **并行写视图**：同批系统并行前先 `World::extract_writes` 取成 `WriteSet`（不 bump revision、不动实体表）；提取期间世界读不到该列、窗口内不许增删实体（`restore_writes` 断言兜底）。批内并行由 `System::supports_parted` / `run_parted` 声明，`Schedule::set_parallel_threads(n)` 显式打开（默认串行）：分区执行——支持 `supports_parted` 的系统并行、其余按注册顺序串行（批内两两无冲突 ⇒ 先串后并等价），CLI `run-world` / `trace` 可传线程数；panic 先还原再 unwind。
- **帧首准备**：`System::prepare(&World)` 是命令结算之后、执行计划之前的**只读**阶段（按注册顺序调用，只重建派生缓存，不能改语义）；刚体表等派生状态必须在这里建，别挪进 `run`——建体要读到帧首父链。
- **宿主阶段位置**：`Schedule::plan()` 把 `PlanStage::Host` 插在第一个 `System::runs_after_host()` 系统之前（没有这种系统才落最后）；动画系统（`animation_state` / `animation` / `animation_apply` / `animation_layers` / `skeleton_pose`）都声明 `runs_after_host`，UI 系统排在宿主之前。不要再假设宿主阶段恒在最后。
- **碰撞事件**：`Simulation::step_with` 每步开头清空瞬态 `World::collision_events`。普通刚体和坡面使用 Rapier 边沿，角色传感器使用角色查询。每个边沿给双方各一条有向 `CollisionEvent`，在 `update` / `fixed_update` 之后派发 `on_collision_enter/exit(ctx, other)`，命令同帧结算。碰撞事件独立于 `WorldData`、快照和 `state_hash`。运动学体每步推送位姿，静态体的几何在建体或换代时更新。

## 项目与编辑入口

- **编辑器资产浏览**：`EditorState::assets()` 只读清单内容目录，路径先走 `normalize_project_relative`，重叠根按规范目录去重，合并后完整排序。隐藏文件 / Windows Hidden / 符号链接与 reparse point / `.meta` 不进入清单。浏览时缓存清单与筛选结果，只绘制可见行。首次索引、显式刷新和依赖检查时可重新扫描。截断的长路径以悬停显示全文。点选预制体不实例化，放置须由明确操作发起。不得在浏览时生成 `.meta` 或改世界。
- **项目宿主**：原生编辑器和播放器由 `ProjectSession` 读取项目清单及登记输入。cooked 播放器由 `CookedSession` 读取并校验清单登记的输入。单世界编辑器可读世界同目录的 `input.ron`。宿主从各自的项目或包根解析 GUID，把动作和轴的完整状态（包括松开后的 false / 0）送入脚本。登记的输入文件读失败或解析失败时报告错误。
- **场景目录**：`crates/xgc-base/src/scene_catalog.rs` 定义逻辑名到规范世界路径的唯一登记，独立保存入口、文件与零基构建顺序。原生 `project.xgc` 第 5 版和游戏包 `cook.json` 第 5 版共用此目录与游戏身份。宿主按[用途](docs/user-guide.md#用户数据与存档)绑定用户目录，禁止向资产根写入槽位。编辑器与 Agent 使用世界路径读写登记场景，读取和体检共用 Store 的根内校验。
- **播放器场景选择**：原生项目和 cooked 游戏包均支持 `--scene`，按当前清单的完整世界路径、逻辑场景路径、唯一文件名主干依次解析。存在同名主干时使用完整路径。游戏包的世界统一写为 `Worlds/` 下的 XGCB，启动及切关按已校验的清单读取。回归见 `crates/xgc-cli/tests/cooked_scene_flow.rs`。
- **MCP 适配器**：`xgc mcp` 只做 `initialize` / `tools/list` / `tools/call` 封装，工具名 = `xgc.agent/1` 方法名把 `.` 换成 `_`，参数与结果原样透传；**不要在这里复制查询 / 编辑逻辑**。工具执行失败放 `isError`，未知工具 -32602，未知方法 / 坏 JSON 走 JSON-RPC 错误码；通知（无 id）不回应。回归 `crates/xgc-agent/tests/mcp.rs`。

## 动画与物理

- **动画事件**：`Animator.events` 是作者数据（`time` 秒数和 `name` 组成结构，Inspector 和 Agent 用同一条 `events[0].time` 路径读写）；`AnimatorSystem` 推进时钟后按 `crossed_events` 跨帧判定并写瞬态 `World::animation_events`（**不进 `WorldData` / 快照 / `state_hash`**），本系统开头清空上一步；脚本宿主在动画系统**之前**，所以 `on_anim_event(ctx, name)` 在下一个固定步收到（别把动画挪到宿主前，会打乱状态机时序）。循环剪辑只在真的跨圈时触发；`started`（首帧）额外派发零时刻事件。新增作者数据字段一律走 `Component::state_fields()` 排除，别只加进 `fields()` 让老场景哈希漂移（`Animator.events` 就是这么做的，回归 `crates/xgc-world/tests/hash.rs`）。
- **glTF 动画**：剪辑挂 `Mesh.animations`（模型内部节点层级），`animated_pose::resolve` 按 `Animator.clip` / `time` 采样成 pose 喂蒙皮路径，状态机用 `animation.state`（`AnimationStateSystem` 支持 `AtLeast` / `Below` + 迟滞、时长缺省 `fade_time`）。`additive`（参考 = 叠加剪辑第 0 帧、权重 0 逐位等于基础）、`layers`（`animation.layers` 结构化层栈；mask 沿 parent 链匹配节点名；基础 + crossfade + additive 之后叠 Override / Additive）、渲染侧交叉淡入（`Animator.blend_from*` 定格旧剪辑时钟 + `glb/crossfade.rs` 局部 TRS 按 alpha 混合）、`root_motion` 均由调度器处理；宿主阶段夹在固定步与动画之间（脚本当帧参数当帧生效）；渲染侧在 crossfade 后 additive 前剥离根轴；CLI / editor / player 三宿主均已接根运动。验收范围见[台账](CUTOVER.md)。
- **根运动**：`Animator.root_motion` 是 RON 快照（`(node:"b_Hip_01", axes:(true,false,true))`，空 = 关；节点名必须显式写，不能猜根节点）；world 侧 `root_motion.rs` 是纯函数（循环剪辑用展开轨迹算跨度增量、fade 按 alpha 混两段增量、轴过滤）；实体位移由宿主在 `step_with` 之后调 `apply_root_motion`（不进默认调度：轨道表来自模型资产，默认调度保持零资产依赖）；轨道表统一由 `MeshCache::root_motion_library` 建一次、CLI / editor / player 同源（去掉任一宿主的应用行都会让该宿主的哈希 / 位移回归变红）；渲染侧在基础 + crossfade 之后、additive/layers 之前把开关轴平移换回绑定值（否则蒙皮与实体双倍前进）；local→world 用 TRS 线性部分（无剪切项）近似，父级非均匀缩放 + 子级旋转与完整矩阵有细微差。
- **刚体建体取世界变换**：位置 / 旋转 / `Auto` 尺寸一律走 `rapier_world/bodies.rs::world_transform`（父链 `local_matrix` 相乘 → `decompose`）；非单位四元数在这里被矩阵分解归一化 —— 直接把它塞给 `UnitQuaternion::from_quaternion` 会得到非正交旋转矩阵（落地接触分叉，2026-11 修过一次）。子实体刚体因此建在世界位置；运动学体每帧推送也用世界变换。分解来源是 glam 语义，XGC 用 nalgebra 实现（残差 ~1e-5 级）。

角色与刚体回归按世界构造区分，保持下列边界。

- `crates/xgc-sim/tests/character_kcc.rs`（水平 KCC + 台阶 + 陡坡挤入 + 顶着墙起跳 / 贴墙下落：撞墙 / 斜墙滑 / 球体阻挡 / 刚体优先 / `Replace` 换代后仍移动 / 默认调度陡坡不挤入 / 小半径胶囊上台阶 / 低台阶抬升 / 带刚体不被角色系统写 / 确定性）
- `crates/xgc-sim/tests/character_ground.rs`（竖直 / 地面 / 坡：自由落体 / 跳跃弧线 / 站地不沉 / 站坡不滑 / 走上 30° 坡 / 走下 30° 坡贴地吸附 / 走出坡沿落地 / 落到箱顶 / 60° 坡上会滑下去 / 50° 迟滞带内站得住 / 地面法线与下滑标志回填 / 瞬态位移跳过重力并写三轴速度 / 确定性）
- `crates/xgc-sim/tests/rapier_schedule.rs`（刚体表：默认调度动态体落地 / `Replace` 换代后仍移动 / 改 `PhysicsBody` 参数会重建 / 稳态帧不重建 / 缩放动画不重建 / 逐字段表驱动（`half_extents` 三个分量各一条）/ `kind` 拼错仍按动态体回写 / 运行期增删只增量修补 / 增量修补不扰动已有刚体）
- `crates/xgc-sim/tests/slope_collider.rs`（坡面碰撞体：陡坡挡住角色 / 上表面与解析坡面逐点对齐 / 改坡面参数后重建 / 带 `physics.body` 的坡让位 / 尺寸退化与非有限参数被跳过 / 下坡同样对齐）。

## 渲染和界面

- **模型材质因子**：实体不带 `render.material` 时用模型自带的 `metallic` / `roughness`（glTF spec 缺省 1.0；内建图元 =  metallic 0.0 / roughness 0.45）；`render.material` 的 `metallic` / `roughness` 只在对应 `metallic_override` / `roughness_override` 为真时覆盖资产或模型值，只设 `asset` 或默认组件不会顶掉模型值；`base_color` 始终相乘（白色为恒等）。`Material::default().roughness = 0.5` 不是模型缺省。
- **内建图元**：生成器必须保持顶点顺序稳定（cube 24 顶点带面法线 / UV、`sphere(0.5, 24, 32)` 平滑法线、cylinder 32 段、plane +Y 法线）；内建图元没有法线时会退回屏幕导数（分面），球面高光与条带会重新出现。
- **UI 脚本 API**：29 个函数分在 `crates/xgc-script/src/{ui_api,ui_focus_api,ui_spawn_api}.rs`，其中 `ui_set_size` 写 `offset_max = offset_min + size`（丢 offset_min 会让血条宽高各小 2 px）、`ui_set_pos` 保持尺寸、文本尺寸 clamp 1..512、半径 max 0、对齐小写匹配、颜色 sRGB→线性（`srgb_to_linear`，alpha 不转）、缺 `ui.element` 的 setter no-op；同帧多次写先读命令队列未结算 `SetField` 再退回 view 快照。焦点三件套只写组件帧末结算，目标非 Button / 隐藏 / 禁用 no-op。图像三件套：`image_tint` 线性、`image_fill` 0..=1 与九宫格互斥（fill<1 矩形与 UV 一起左裁）、`keep_aspect` 复用 `image_mode="preserve"`；旧 `slice` 四值仍单值简化。`ui_spawn_*` 走 `Command::Spawn`（六件套、id 用 `WorldData::next_id`、同帧靠 `ScriptView::pending_spawns`、失败返 0；焦点排他要算 pending）。回归 `crates/xgc-script/tests/{ui_layout,ui_focus,ui_image,ui_spawn}.rs` 与 `crates/xgc-render/tests/ui_image_fill.rs`。

- **UI 覆盖层 SDF**：圆角公式（`fill = 1 - smoothstep(-0.5, 0.5, d)`、边框环带按覆盖率混色），`radius == 0 && border_width == 0` 的纯色矩形直接返回实例色；焦点环画在背景之后；内容区 inset = `padding + border_width`。WGSL 在 `renderer/ui.wgsl`，改实例字段必须同步 `renderer/ui_batch.rs` 的 80 字节布局。回归 `crates/xgc-render/tests/ui_border.rs` 和 `ui_atlas.rs`。
- **截图裁剪面**：相机优先级 = 显式机位 > 场景相机实体 > 顺光自动取景；**近 / 远裁剪面一律由 `shot::clip_planes` 按场景包围球重算**，不要读相机组件 `near` / `far`——差 0.08 就能把高处投射体裁出 CSM 第 0 / 1 级深度图。回归 `crates/xgc-render/tests/shot.rs`。
- **画面对照**使用 `xgc gate <世界.json> <资产根> <参考目录>`。按帧核对实体和状态哈希，驱动信息缺失时只把总差异列为诊断，结构差异仍有硬阈值。详见[参考手册](docs/reference.md)。

- **视觉对等判定**：`xgc parity <旧图> <新图>` 用 `diff::parity_report` 把结构性差异（单通道 ≥8）拆成「轮廓 1 px 带内」与「内部」：轮廓像素 = 中心像素与 8 邻域任一分量差 > `PARITY_EDGE_THRESHOLD = 40`（与 ≥8 是两个独立口径），两张图各判一次取并集；门槛 = 内部结构性 ≤ 0.01% 且总结构性 ≤ 0.1%（`mean_abs` / `max` 只记录）。状态对齐帧（第 1 / 150 帧）内部仅 9 / 30 像素；第 200 / 300 帧的内部差异来自动态体状态漂移（软阴影边缘 / 面着色），由 `xgc gate` 端到端口径守。

## 状态与验收

优先级见[差距分析](../Docs/差距分析.md)，最新证据与尚未通过的项目见 [CUTOVER.md](CUTOVER.md#仍开放的割接条件)。

## Token 纪律

- 先读本文件 + README；不要读 `target/` 或整份主文档。
- 每轮只动一个可验证的垂直切片；先跑测试再写总结。
- 长任务交给子智能体时，给它**文件路径 + 不变量 + 验收命令**，不要复制整份设计。
