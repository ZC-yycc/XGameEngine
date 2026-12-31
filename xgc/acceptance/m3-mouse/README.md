# M3 鼠标手势与三档窗口验收

[验收脚本](scripts/verify.py)使用原生 [LanternHarbor](../real-project/README.md) 项目。先让同一批构建的 CLI 在独立副本上读取并保存港口场景，以保存后的字节为对照。每次操作从另一份副本开始，首次保存必须与 CLI 一致。

| 项目 | 通过条件 |
|---|---|
| 窗口 | 缩放 100%，客户区高度 720，宽度分别为 1280、1440、1920。每档各做平移、旋转、缩放三项。 |
| 拖动 | 选中实体 5 `DockPostB`，沿红色 X 轴移到 `[-3, 0.55, 3.3]`，或沿红环正转 90°，或向外拖红色方块至 1.5 倍，缩放为 `[0.27, 1.1, 0.18]`。 |
| 保存 | 仅预期的局部变换、对应的世界变换和修订号可以变化。数值容差为 10⁻⁵。 |
| 撤销与重做 | 一次撤销并保存后逐字节恢复对照，一次重做并保存后逐字节恢复拖动结果。关闭后文件不变，体检零问题。 |

## 游戏统计与选帧

按[游戏画幅与安全区](#游戏画幅与安全区)设置环境。从仓库根目录执行以下测试。无渲染时确认等待提示，右侧停靠、最大化、关闭找回均不改工程。在 Dawnline 三档对照 `game`、`scene`、`profiler` 和 `paused` 截图，核对两台相机的纹理尺寸及 HUD 计数。冻结后选帧，前移再后移回到原帧。清空再记录，暂停重绘不增加样本，连续两次单步各更新一次，停止恢复原世界。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored hierarchy_tests::stats::
```

## 保存与重开采样

沿用[游戏统计与选帧](#游戏统计与选帧)的环境，使用支持设备时间戳的显卡，在仓库根目录运行。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored profile_archive_
```

- [界面测试](../../crates/xgc-editor/src/app/hierarchy_tests/stats.rs)在 Dawnline 单步两次后采集 GPU，放大范围并保存。在三档查看 `saved`、`opened`、`fixed`、`damaged` 和 `right`。重开要还原帧号、可见帧序列、GPU 区间数与总跨度。查看上一帧的固定步不能定位现场脚本。
- 截断捕获末尾再打开，保留上次记录。修复后重新打开、停靠、关窗找回，回到原现场帧。停止还原世界和编辑选择。
- [文件检查](../../crates/xgc-editor/src/app/stats/archive/tests.rs)拒绝目录落入工程、身份缺失、选帧越界、倒序和无效计时。示例工程检查前后对照内容摘要和修改时间。

## 采集模块与范围

沿用[游戏统计与选帧](#游戏统计与选帧)的环境，改用 `--include-ignored profile_range_`。

- 在 Dawnline 暂停并单步十次。三档核对 `zoom`、`gaps`，先后选择第 9 和第 10 步。没有设备时间戳时留空，切换指标后选中的帧号不变。
- 查看 `range` 和 `calls`。从右向左框选区间，前移与两种峰值都不能越界。恢复全部样本并停靠右侧，检查相机绘制数。
- 查看 `disabled` 和 `enabled`，关闭、恢复固定步采集后各执行一次单步。只有后者产生计时，停止后世界与原文相同。

## 固定步采样

沿用[游戏统计与选帧](#游戏统计与选帧)的环境与命令。查看[专项测试](../../crates/xgc-editor/src/app/hierarchy_tests/stats.rs)的 `steps`、`peak`、`steps-right` 和 `steps-max` 三档截图。核对单步的物理、动画、脚本与回调目标。定位后继续单步，冻结的帧应保持原值。恢复录制，推进 51 毫秒应归入同一帧的三个固定步。随后的零步帧不能沿用旧读数。停止后恢复最初的选择和场景。

另测游戏主动暂停不派发物理与动画，关采集再开不带旧样本。加 `--nocapture` 查看相同输入和预热下交替开关采集的每步耗时及世界摘要，见[测量记录](../../../Docs/决策记录.md)。

## 设备与模型采样

使用[游戏统计](#游戏统计与选帧)的只读 XGame 和项目外截图目录。需要支持时间戳的 GPU。执行以下命令。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture profile_device_
```

三档核对 `gpu`、`gpu-right`、`gpu-max` 和 `gpu-warm`。首次重建缓存应有读盘、解码与上传，热帧没有模型读盘。前一帧不能出现后一帧的 GPU 结果。外部时间戳查询未结束时保留原查询并提示重试，禁用时间戳的设备应明确缺项。1280 宽时右侧停靠后，从 Game 的 Tabs 旁点击关闭，按钮不能独占第二行。固定机位交替开关采样，比较[重绘开销](../../../Docs/决策记录.md)。

## 实窗呈现记录

沿用[游戏统计](#游戏统计与选帧)的环境，选用空的项目外输出目录。从仓库根目录运行。导出器核验[原始采集](../s6/README.md#桌面首像素输出)后新建 JSON，不覆盖已有文件。也可指定其他带完整阶段校时的原始归档及其中的日志名。

```powershell
python -B -X utf8 xgc/acceptance/test_window.py
python -B -X utf8 xgc/acceptance/profile_export.py xgc/acceptance/s6/evidence/window-20261228/continuity.zip continuous-1.log "$env:XGC_WINDOWS_OUTPUT/probe.json"
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored profile_display_
```

三档核对 `first`、`missing`、`peak`、`display-right`、`display-max` 及 `recovery`。缺测帧、超限区间与[逐帧复算](../../../Docs/决策记录.md)一致。关闭再打开保留选择，读入截断副本保留上次报告，修复后可重新读取。返回现场时仍停在原帧。另测编号重复、时间倒序、缺失身份及计数不匹配。

## 候选场景与切关

按[游戏统计与选帧](#游戏统计与选帧)准备环境。使用 XGame 同级的 Dawnline，工程外的独立截图目录。从仓库根目录运行。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-host --test scene_switch
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture loading_scene_
```

[宿主测试](../../crates/xgc-host/tests/scene_switch.rs)覆盖损坏模型、就绪后场景改变或脚本损坏、过期与重复操作、激活前取消、同场重开及历史上限。[工作区实测](../../crates/xgc-editor/src/app/hierarchy_tests/loading.rs)在三档窗口依次核对 `request`、`cancelled`、`failed`、`checking`、`ready`、`load-max`、`activating`、`summit` 及 `stopped`。仅在测试读入时注入一次缺失模型，原场景代际必须为零。重试后停靠右侧，关闭找回不改变进度。确认后仍保留旧关卡，单步才切换。顶部高亮、层级和运行场景一致。停止后逐项比较初始世界和选择。分区预取性能另见 [S5](../s5/README.md)。

## 视口模型驻留

沿用[切关](#候选场景与切关)的环境，先执行下列命令。临时工程把一个显示距离 3 米的文件模型放到相机前方 28 米，另放一个可见立方体。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --lib -- loading_cache_ prefetch::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored loading_cache_ loading_scene_
python -B -X utf8 xgc/acceptance/s5/test_streaming.py
```

- 三档核对 `failed` 到 `recovered`。损坏的模型进入冷却，用 Fir.glb 修复后手动重试，确认 2592 字节的模型已交付 GPU，视口中的立方体不变。核对 `filter`、`cache-right` 与 `cache-max`，复制结果须为完整模型引用。Dawnline 的 `summit-cache` 对照切换后的八个驻留模型。
- 检查最大化期间单步切入空世界，恢复后旧 CPU 和 GPU 项均为零。在设备交接前反复切换，上一代后台任务和缓存均不得交付给下一代。原预算按 [S5 归档和恢复条件](../s5/README.md#恢复采集)独立判断。

## 回放审阅与故障复验

沿用[切关](#候选场景与切关)的截图目录和线程设置。指定同次构建的播放器，从仓库根目录运行。

```powershell
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-player
$env:XGC_PLAYER = (Resolve-Path xgc/target/debug/xgc-player.exe).Path
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-host -p xgc-player -- replay_report_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture replay_report_
```

- [播放器](../../crates/xgc-player/tests/scene_flow.rs)分别检查缺失入口、切关失败和脚本错误。核对第 0、1、2 步及已完成步数，另查[整包身份](../../crates/xgc-player/tests/player.rs)。故障文字、输入注释及本机路径不得进入导出资料。
- [编辑器](../../crates/xgc-editor/src/app/hierarchy_tests/replay_report.rs)分别在第 3 步触发脚本异常和切关失败。用 CPU 重放前三步，检查同一步按下和松开的顺序、错误位置、清单、播放器、初始世界和已完成轨迹。检查还原的第 3 步[变换差异](../../../Docs/决策记录.md)和同设备采集帧，原有世界摘要相同仍能定位。
- 三档核对 `log`、`difference`、`before`、`right`、`max`、`conflict` 和 `export`。关闭找回后损坏轨迹，应保留上次结果并禁止复用过期路径。恢复原文后可导出。整个过程不改编辑世界。当前只读审阅上限为一百万步，输入文件至多 8 MiB，轨迹和单张截图各至多 96 MiB。

## 材质命令审阅

沿用[切关](#候选场景与切关)的截图目录和线程设置。使用临时工程，从根目录运行。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-world --test material_snapshot --test project_attachment_stamps
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-agent --test project_authoring --test mcp_project_components
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture material_plan_ inspector_mixed_
```

[双入口操作](../../crates/xgc-editor/src/app/hierarchy_tests/material_plan.rs)在两个同源工程选 #13、#14，把界面复制的命令原样送入 MCP。加载、分页查询、计划均不得创建锁。检查金属度与覆盖位、相同键重试的回执、一次撤销及重做，保存后逐字节比较两文件并重开。统计从加载到保存的 JSON-RPC 响应长度，不含换行。核对[实测结果](../../../Docs/决策记录.md)。另测过期独立快照、目标占用和删除、连续写同一字段、回滚后保持继承、换选与取消。

三档核对 `menu`、`input`、`review`、`right`、`max`、`conflict`、`applied`。关闭后找回审阅，外部修改阻止应用，恢复原文后重试。应用只动内存，另行保存才修改场景。

## 试玩与玩家菜单隔离

沿用[画幅复验](#游戏画幅与安全区)的工程与输出目录。从仓库根目录运行下列测试。在 Ridge 对照三档 `play`、`window` 和 `stop`。试玩工具栏和窗口菜单只提供作者工具，单步后仍能停止并恢复原场景。编辑器个人偏好和工程设置入口均应保留。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored preview_boundary play_controls game_window_hud_and_focus_follow_image
```

再跑[游戏内设置实窗](../README.md#玩家设置)，核对玩家从游戏内保存语言和键位，重开、取消、重置及不同用户与游戏的隔离。编辑器执行 Play、Pause、Step、Stop 后，原玩家设置不变且未创建预览设置文件。

## 暂停字段对照

沿用[游戏画幅](#游戏画幅与安全区)的工程和目录，运行下列测试。Ridge 选 Courier，暂停单步，在三档核对 `paused`、`compare`、`all`、`next` 与 `stop`。观察位置变化与运行时新增的速度，不把新增字段补成编辑默认值。锁定后换选择、搜索和复制两侧值。切场后同一编号也不能复制原场景中的值。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture runtime_fields_
```

Windows 从 `xgc` 运行 [verify_runtime_fields.py](scripts/verify_runtime_fields.py)，用 `--bin` 和 `--out` 指定同次构建与新的证据目录。在独立副本复核步号更新、返回属性、停止后恢复选择和文件不变。

## 游戏画幅与安全区

按[同屏复验](#scene-与-game)设置播放器、XGame 和截图目录。XGame 同级须有 Dawnline。运行下列测试。核对 Ridge 三档的 `fit`、`scale`、`actual`、`safe`、`devices`、`portrait`，检查越界框、竖向渲染尺寸和关闭检查线后的游戏纹理。放大至两倍，平移后点中原按钮，移到隔壁视口时游戏没有光标坐标。由 Game 打开 Gizmos，核对画面和步号。双视图单步前切入原像素并打开安全区，与播放器逐帧对照。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture game_display_ game_window_
```

Windows 从 `xgc` 运行 [verify_game_display.py](scripts/verify_game_display.py)，以 `--bin` 指向同次构建目录，`--out` 指向全新目录。对照 Ridge 独立副本的像素和文件摘要，说明文字不得盖住游戏或其他面板。

## 试玩控制

按[手柄复验](#场景变换手柄)设置 XGame、截图目录。用同次构建的播放器设置 `XGC_PLAYER`。三档在另存的独立工程中去掉原生插件声明，仅运行内置系统和 Lua。检查开始试玩、释放输入、暂停、单步、最大化和停止六张截图。选择、草稿、撤销和最大化状态都应复原。用固定时钟停在第 1 步，单步到第 2 步，再恢复。另用两个碰撞体核对持续重叠仍标记第 1 步的进入事件。搜索无结果与未运行、没有记录须可区分。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture play_controls_ game_window_ log_search_does_not_press_game_keys
```

[实窗复验](scripts/verify_game_view.py)沿用[同屏步骤](#scene-与-game)，额外检查暂停后左侧计数随单步变化，停止后还原编辑按钮。

## 场景辅助线与暂停碰撞

按[手柄复验](#场景变换手柄)设置工程和输出目录。三档都在 XGame 选择 Spinner，打开 Game 和 Gizmos。核对底部和右侧窗口、图标、轮廓、线框与灯光，关闭后仍能点选 Fox。对照开关前后 Game 的实际像素和场景数据。在角色场景的内存副本中去掉脚本并给角色固定速度，依次核对未采样、空、进入、持续和离开。触发器保持金色，重叠时才有绿色角色胶囊。双方可相互定位，隐藏线框不改变 Game 和状态哈希，停止后恢复编辑选择和原场景。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-sim --test collision_inspection
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --lib -- gizmos_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture paused_collision_ gizmos_
```

Windows 实窗从 `xgc` 运行 [verify_contacts.py](scripts/verify_contacts.py) 和 [verify_gizmos.py](scripts/verify_gizmos.py)，用 `--bin` 指向含编辑器的目录，`--out` 分别给两个尚不存在的目录。脚本仅向本次启动的窗口投递操作，退出后比较场景或工程副本。

## 场景着色检查

按[手柄复验](#场景变换手柄)设置工程和截图目录。运行[双视口测试](../../crates/xgc-editor/src/app/hierarchy_tests/shading.rs)和[材质读回](../../crates/xgc-render/tests/shading.rs)。三档均选 Fox，核对 `modes` 菜单、角轴旁模式名与 `base`、`normal`、`metal`、`rough`、`uv` 五张图。各通道要能相互区分，Game 必须逐像素不变。最后 `lit` 与 `original` 的 Scene 纹理、选择、世界和撤销状态相同。另在开启 TAA、泛光和曝光的平面上核对四通道值、UV 两色及改写金属度后的新读数。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture scene_shading_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --test shading -- --nocapture
```

## 切回场景页签

按[观察机位与网格](#观察机位与网格)配置截图目录，确保 XGC_SAVE_PROJECT 与 Dawnline 同级。在仓库根目录运行。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored scene_tabs_
```

三档比较 `ridge`、`summit`、`returned`。选 Ridge 的 Hood，切正交，分别搜索对象和变换属性。切到 Summit 应显示该关自己的机位且没有选区。返回后检查 #3、查询和相机矩阵，再逐字节对照 Scene 的 GPU 纹理。临时工程另验两个场景使用同一份数据、清搜索回到原选择或空选区、保存后多选、放弃与取消、外部更改后重置，以及从材质引用定位时保留拾取保护。

## 观察机位与网格

[三档测试](../../crates/xgc-editor/src/app/hierarchy_tests/navigation.rs)沿用[手柄复验](#场景变换手柄)的环境变量。先聚焦 #24、#22 和 #25，最大化再恢复，核对原始视口矩形和属性查询。检查三次后退、前进、Home 以及六向平行拾取线。对照 `both`、`top`、`crate` 和 `grid`。点击 Y 角轴不改选择，隐藏上方箱子后同一位置命中 Spinner，开启网格后 Game 纹理不变。

在仓库根目录运行。Windows 的[独立窗口](scripts/verify_navigation.py)另建工程副本并建立空锁文件，按 100% 缩放投递消息。对照操作前后的文件内容、修改时间和两次返回的视口像素。截屏期间保持桌面可用。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture scene_navigation_
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_navigation.py --out "tmp/nav-$([guid]::NewGuid())"
```

## 场景变换手柄

在仓库根目录执行。港口的桌面鼠标步骤见[复跑](#复跑)。下面的[工作区测试](../../crates/xgc-editor/src/app/hierarchy_tests/handles.rs)只读打开 XGame，直接向 egui 送指针和按键，保存三档 GPU 截图。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_FOCUS_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/handles-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture app::gizmo_tests:: hierarchy_tests::handles::
```

- 对照 `axes` 与 `local`，平台 #13 绕 Z 正转 90°，子项 #14 的 X 箭头向上，拖 0.5 米后 #15 同步移动。核对撤销与重做的整个世界。
- 核对 `turn` 的累计角、步长和提示。Esc 后保持选择，原先可重做的编辑仍可用。再转 210° 松手，对照枢轴相对分支中心的圆周位置。
- 核对 `scale`、`uniform`、`single`。中心菱形和 X 方块分别拖到 1.5 倍，包围盒中心不动，各撤销一次恢复。

## 场景框选

沿用[多选与改父级](#多选与改父级)的三个环境变量，在仓库根目录运行。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture marquee_ handle_drag_ scene_flags_compare
```

检查三档 `area`、`selected`、`cancel`、`toggle`、`add`。只读 XGame，隐藏 #13 分支并禁选 #16 后框选，须包含 #22–25，排除地面、隐藏和禁选对象。1280 档右缘的球体只部分入框。取消保留选择，反向框支持切换和追加，变换柄仍能拖动与撤销。另用 S6 临时城市核对原始摘要与左右范围，用最小场景检查打开、编辑其他对象、保存再打开后网格的唯一世界位姿。
- 在上述环境运行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored marquee_ handle_drag_ workspace_click_selects scene_navigation_compass_ hud_canvas_at_three placement_from_card_and_drag`。按下离窗再返回、松手后同帧移向别处都要与普通框选命中相同。检查手柄终值、HUD 文本位置、场景单击、方位盘归属及两次点击放置的根位置。

## 场景差异评审

沿用[场景显隐与拾取锁](#场景显隐与拾取锁)的串行和截图目录设置。两个临时会话各改一个不同对象，同时给 #13 改不同名字。三档从 `failed` 的 Review Changes 进入非模态工作页。`bottom` 和 `large` 核对三列版本和值，`side` 在窄栏逐行显示，`closed`、`back`、`local` 检查关闭、找回与筛选。三项差异要分别可点。

用 Show Field 定位 #14 的 `core.name.value`，核对 `field`、`return` 和 `locked`。返回须保留 #14，锁定后不能跳到 #13 的属性。另验保存、关闭、切场三条失败路径，清搜索与恢复布局后保持目标，长值换行、损坏文件修复、差异换类、原行消失、撤销和倒排数据零误报。[交互回归](../../crates/xgc-editor/src/app/hierarchy_tests/changes.rs)同时检查磁盘字节和可撤销草稿。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored scene_changes_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-world --test material_snapshot
```

## 隔离选择与批量拾取锁定

沿用[场景显隐与拾取锁](#场景显隐与拾取锁)的只读工程和截图设置。三档对比 `base`、`menu`、`isolated`、`exit`。隔离展示场景的 #13 和 #16，Scene 相机在 1280、1440、1920 宽分别改变 107565、167512、307309 个像素，Game 三档均为零差异。退出后两个相机都与初始画面逐像素相同。另验独立子项标记、切换选择、批量解锁、工具栏取景和玩家菜单边界。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture scene_isolation_ scene_flags_ preview_boundary_ scene_group_
```

## 场景分组

沿用[多选与改父级](#多选与改父级)的串行设置及截图目录。三档检查 `menu`、`group`、`undo`。选择平台、平台中层和立柱，只产生一个容器并保留原父子关系与世界姿态。测试覆盖单次撤销、重做、保存重开、旋转与缩放过的共同父级、零缩放和误选实例子项。另在 S6 的 50,000 个实体中复制首尾网格到顶层，分组、移动 2 米、逐项撤销，核对坐标及最终世界摘要。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture scene_group_ selection_clipboard_ selection_focus_frames child_snapshot_keeps paste_hidden
```

## 整组复制与取景

沿用[多选与改父级](#多选与改父级)的串行设置及截图目录。先复制 #24，再复制 #13、#14 和 #22，粘贴后从 7 个变为 13 个，只选中两个新根。三档查看 `duplicate`、`focus`、`undo`，原位复制、放大两倍并按 F，应能看全两组副本。两次撤销恢复原世界。另验跨分支嵌套引用、外部引用失效、祖先缺失和环。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored selection_clipboard_ selection_focus_frames paste_hidden child_snapshot_keeps play_blocks_clipboard
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-world --test prefab_field_revert -- scene_branch
```

## 整组变换和对齐

沿用[多选与改父级](#多选与改父级)的串行设置及截图目录。临时工程来自展示场景的两棵完整分支。三档 `move`、`rotate`、`scale`、`align` 分别检查平台 #13、中层 #14 和立柱 #22 的选择、可用控件及变换后位置。每次独立撤销回到原始世界。再按父子同选、保存重开、循环、孤立分支和父缩放为零逐项复验。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored selection_transform_ inspector_mixed_
```

## 多选与改父级

从仓库根目录运行。三档只修改内存，Windows 实窗在新目录创建五对象副本，要求 100% 缩放，测试时会短暂置顶并移动鼠标。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/parenting-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture hierarchy_reparent_
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor
Push-Location xgc
python -B -X utf8 acceptance/m3-mouse/scripts/verify_parenting.py --out "$env:XGC_WINDOWS_OUTPUT/native"
Pop-Location
```

- 对照 `group`、`cycle`、`blocked`、`over`、`moved`、`undone`。选中 #14、#15 和 #22，拖到 #15 拒绝，拖到 #12 后 #15 仍属于 #14。五项世界姿态逐分量误差小于 0.0001，一次撤销回到原始数据和保存点。
- 负缩放与旋转、旧派生值、孤立分支、空物体、竖屏 HUD、预制体来源、取消、换选和过滤后删除分别回归。实窗检查松手不落盘、保存后父级和世界姿态、撤销与重做的保存字节。

## 分支删除

从仓库根目录执行。GPU 用例只改内存。独立实窗用原工程的地面、三层平台和相机生成新场景，无外链资源及插件。实窗要求 Windows 100% 缩放。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/removal-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture hierarchy_removal_
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor
Push-Location xgc
python -B -X utf8 acceptance/m3-mouse/scripts/verify_removal.py --out "$env:XGC_WINDOWS_OUTPUT/native"
Pop-Location
```

- 三档对照 `review-*`、`cancel-*`、`removed-*`、`restored-*`。检查平台的三个编号、取消后选择、删除后剩余分支与一次撤销后的世界数据。
- 搜索隐藏子项、关闭层级再找回、底部停靠、长清单末行、父链有环、切换选择和确认前改变父级均有独立回归。普通对象和预制体都要保存后重开检查引用。
- 实窗检查取消后保存无变化，确认不提前写入，保存后仅剩地面和相机。分别对撤销及重做保存结果做逐字节比较。

## 场景根和行内改名

在仓库根目录运行。GPU 用例在内存中改名并撤销，保存和重新打开使用临时工程。实窗在 100% 缩放下只向本次启动的港口副本投递按键和关闭请求。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/naming-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture hierarchy_naming_
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor
Push-Location xgc
python -B -X utf8 acceptance/m3-mouse/scripts/verify_hierarchy.py --out "$env:XGC_WINDOWS_OUTPUT/native"
Pop-Location
```

- 三档检查 `collapsed-*`、`draft-*`、`named-*`、`undo-*`。同名的 #21 和 #22 只改后者，确认多语言字形、选中行、属性值与撤销一致。
- 在独立工程验证同名目标、右键、筛掉原行、关闭再找回、阻止保存与切换、冲突重试、无名对象的首次命名和撤销，重开后核对预制体标记。
- 实窗改第一行和第五行的名字。发关闭请求后场景摘要不变，继续按 Enter 再保存，按实体编号比对全场名称。核对港口原件摘要。

## 场景显隐与拾取锁

在仓库根目录用真实 GPU 串行运行。源码工程只读，换场和发射器隔离用例另建临时场景。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/flags-$([guid]::NewGuid())").FullName
$env:XGC_PARTICLE_OUTPUT = $env:XGC_WINDOWS_OUTPUT
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture scene_flags_ particle_preview_at_three_widths
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --test particles
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --lib -- scene_flags_ picking_respects_
```

- 三档逐一比较 `both-*`、`locked-*`、`hidden-*`、`restored-*`。锁定 #16 再点方块中心，应命中 #12。隐藏也能点穿，只有 Scene 改变，恢复后重新选中 #16。用 `branches-*` 检查 #13 和 #22 及后代的状态、编号和名称。
- 同机位验证两张纹理上的粒子一致，隐藏发射器只影响 Scene，下一帧无残留。独立预览保留来源实体编号，Game 不接收属性栏重播的粒子。
- 关闭层级后让脚本进入同样含有 #1 的另一关，检查运行状态隔离，停止后恢复原分支。检查层级搜索、编号复制、单独清除两种开关、撤销栈、世界数据和只读工程文件。

## 层级搜索与返回

准备好 XGame 后从仓库根目录执行。以下命令进入 `xgc`，串行跑[交互和布局取样](../../crates/xgc-editor/src/app/hierarchy_tests/search.rs)与[聚焦复验](../../crates/xgc-editor/src/app/hierarchy_tests/focus.rs)。GPU 用例只读打开原工程。

```powershell
Set-Location xgc
$env:RUST_TEST_THREADS = '1'
$env:XGC_COMPONENT_PROJECT = (Resolve-Path ../projects/XGame).Path
$env:XGC_FOCUS_PROJECT = $env:XGC_COMPONENT_PROJECT
New-Item -Force -ItemType Directory -Path "$env:TEMP/xgc-focus" | Out-Null
cargo test --locked -p xgc-editor --lib hierarchy_tests::search:: -- --include-ignored --nocapture
cargo test --locked -p xgc-editor --lib focus_shortcut_and_double_clicks_match_at_three_widths -- --ignored
Set-Location ..
```

1. 在临时目录 `xgc-hierarchy-navigation` 查看 1280、1440、1920 三档图。搜索 `platform.top`，`matches` 中仅 #15 命中，#13 和 #14 较淡，计数为 1 / 24。连续八帧检查标题、计数、三行编号和视口位置。
2. 选 #15，`link` 中点 `Platform.Mid #14`，再从 `parent` 点父级到 #13。返回两次取回 #15 和属性查询 `core.parent`。清空层级搜索恢复 Ground。核对 `filter` 的编号开关和组件列表。世界数据、撤销栈与工程文件均不变。
3. 无 GPU 用例覆盖同名消歧、长编号、组件增删和撤销、折叠与滚动恢复、跨 Play 返回失效。筛掉当前选择后按 Delete 应无操作。布局取样条件和结果见[实测记录](../../../Docs/决策记录.md#验证与测量)。

## 预制体实例与来源

准备好 XGame 后在仓库根目录运行[层级实例回归](../../crates/xgc-editor/src/app/hierarchy_tests/instances.rs)。普通用例在临时工程中验证写回及来源失效，GPU 用例只在内存中修改原工程的草稿。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_COMPONENT_PROJECT = (Resolve-Path projects/XGame).Path
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy_tests::instances:: -- --include-ignored
```

| 核对范围 | 通过条件 |
|---|---|
| 系统临时目录 `xgc-instance-source` 下的 `filter` 和 `filtered` | 1280、1440、1920 三档选择只看实例，保留 #22–24。排除同名的普通对象 #21，计数为 3 / 24。 |
| `changes` 和 `source` | 将 #24 改名为“柱顶”。连续八帧核对编号、计数和视口。#22、#24 有铅笔，#23 无。菜单列出 `core.name.value`。定位只显示 `Prefabs/Pillar.prefab.json`，放置工具保持关闭。返回后撤销改名并清空查询，恢复 #21 和原世界。 |
| 临时工程 | 仅移动实例根无覆盖。子项修改在折叠根可见。写回一个实例后，另一个保留旧值的实例出现差异。缺失、损坏或移走来源时不选中其他同名资源，重新定位不显示旧卡片。 |

完整写回流程另见[预览与确认](../m3-apply/README.md#写回预览与确认)。测量与取舍见[实测记录](../../../Docs/决策记录.md#验证与测量)。

## 层级空白处创建

准备好 XGame 后从仓库根目录运行[创建交互](../../crates/xgc-editor/src/app/hierarchy_tests/creation.rs)与[嵌套引用回归](../../crates/xgc-world/tests/prefab_field_revert.rs)。GPU 用例从只读打开的 XGame 另存独立工程，在副本的 sandbox 操作。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_COMPONENT_PROJECT = (Resolve-Path projects/XGame).Path
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-world --test prefab_field_revert scene_branch_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy_tests::creation:: -- --include-ignored
```

| 核对范围 | 通过条件 |
|---|---|
| 系统临时目录 `xgc-hierarchy-creation` 下的 `blank` 和 `name` | 1280、1440、1920 三档从相机下方打开菜单，未复制时粘贴禁用。输入“路灯”并取消，原世界不变。另测搜索无结果时取消不改清单与查询，确认后定位新对象。 |
| `model` 和 `created` | 从标题打开模型选择，选 Box.glb，连续五帧核对按钮位置及视口。创建后层级、模型字段和视口指向同一方块。一次撤销恢复原世界。 |
| 拖放与保存 | 拖入模型后切换内建网格，保留手填名称，命名框和确认按钮坐标与首帧相同。名称框按 Enter 确认。损坏预览文件时不领号，修复刷新后可重做，保存重开核对 GUID。 |
| 粘贴与焦点 | 筛选 #22 再复制，粘贴得到含两个子项的新实例，场景父级重映射，来源编号不变。单独复制 #24 保留世界姿态并脱离原实例。嵌套引用中的外部 #0 消失时拒绝粘贴。文本输入、切场后和 Play 中不创建副本。 |

## 属性目标锁定

从仓库根目录运行。只读 XGame 的 GPU 用例对比内存数据。暂停切关与删除恢复使用临时工程。独立实窗要求 Windows 100% 缩放。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/inspector-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture inspector_target_
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor
Push-Location xgc
python -B -X utf8 acceptance/m3-mouse/scripts/verify_inspector.py --out "$env:XGC_WINDOWS_OUTPUT/native"
Pop-Location
```

- 三档查看 `locked`、`adding`、`added` 和 `follows`。锁定 #14，改选 #22，工具栏预制体操作指向 #22。速度组件只添加到 #14，一次撤销还原。另测锁定实例后选中普通物体仍能按原来源还原字段。
- 对照 `runtime`、`stopped`、`missing` 和 `recovered`。两套世界独立锁定，运行切关后同号实体不可接管旧锁。关闭面板、改变停靠再找回不丢目标。删除后无写入口，撤销恢复。
- 实窗锁定 #14，层级改选 #15。移去父级，保存、撤销、重做及重开，逐项核对两者世界姿态和 #15 的父编号。组件搜索还要拒绝通过 Enter 或点击直接创建无效父级与实例关联。

## 共有字段与重置

沿用[属性目标锁定](#属性目标锁定)的环境变量，在仓库根目录运行。三档 GPU 只改内存，保存回读使用独立副本。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture inspector_mixed_ gizmos_guides_do_not_duplicate_
```

- 对照 `common`、`compare` 与 `same`。选择 #13 与 #14，展开位置，检查各行编号和坐标。采用 #14 后两行局部值相等。撤销后重置，`zero` 中两个对象的世界位置都回到原点，未选中后代保留局部偏移。
- 在 `names` 搜索共有名称，采用 #13，撤销后子项名恢复。对照 `single` 与 `returned`，单选重置再撤销，世界数据应与打开时相同。
- 内置字段帮助和悬停提示使用英文。检查位置详情显示 **Position relative to the parent**，逐层遍历内置清单，覆盖列表、枚举与嵌套字段。插件说明保留原文。
- 另测父子同时修改后保存重开、单轴键盘修改、连续拖动撤销与重做、重复重置无额外历史、父级环整组拒绝、锁定时仅重置锁定对象。
- XGame 中选 Ground 和 Platform.Mid，对照 `body-inactive`。半边长应标出 #14 不适用，不能重置。改选 Ground 和 Platform，对照 `body-mixed`、`body-same`、`body-reset`、`body-undo`。摩擦系数从 0.7 和 0.5 统一为 0.7，撤销再重置为 0.5，最后撤销还原场景。
- 多选 Crate.A 和 Crate.B，先取景，再开关 **Collision**。对照 `body-solid`、`body-off`、`body-trigger`、`body-restored`。分别检查 24 条绿色边、无选中轮廓、勾选 **Overlap only** 后 24 条黄色边和撤销后恢复绿色。另测逐个隐藏与找回、全场辅助线去重、非法参数整组拒绝后重试、独立工程保存重开及重力倍率对暂停单步的影响。
- 在层级搜索 `t:particle.emitter` 后多选 #33 和 #34。编辑共有属性搜索时按 Esc，原层级筛选和选区都应保留。对照 `emit-mixed`、`emit-same` 和 `emit-reset`，采用 #34 的发射量后重置。撤销一次，单选 Torch，定格在两秒处取景，再撤销一次。对照 `emit-preview` 与 `emit-undo`，两次的存活数、位置、半径和颜色都要与整场模拟对应的火焰逐个一致。
- 另测八项独立字段采用、重置和撤销，原文草稿经 **Return to Emitter** 找回后仍能单独应用。检查区间端点冲突时整组拒绝、种子相邻大整数输入与取消、重力单轴和透明度单改、保存重开后首个 Play 单步与修改后相同。
- 用 `inspector_mixed_particle_settings_` 复验扩展参数。对照三档 `settings-mixed`、`settings-same`、`settings-reset`，采用 #34 的混合方式，重置再撤销两次。比较 120 步后的全部粒子与原始配置。在独立副本中验证暂停单步、停止、保存和重开。
- 对照 `settings-blocked` 和 `settings-source`，未知字段须阻止全组写入，点 **Inspect #34** 看到原文，定位不产生撤销记录。另测逐项重置、无效方向、形状和时长前置条件、找回草稿。在独立副本中将方向设为 (0.01, 0, 0)，在首轴按向下键再回车。保存后方向保持原值。
- Windows 100% 缩放下，在仓库根目录执行 `python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_inspector_escape.py --out tmp/inspector-escape`，每次使用新目录。脚本只向后台副本窗口投递输入。在属性搜索框按 Esc 后，Torch 选中行、右侧标题保留。对照 `seed-draft` 和 `seed-esc`，种子 7 输入到 78 后按 Esc 应恢复为 7，两份工程内容和修改时间都不变。

## 双击引用定位

沿用[属性目标锁定](#属性目标锁定)的环境变量和构建命令。从仓库根目录运行，实窗用独立的 XGame 副本和 100% 缩放。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture inspector_locate_ locate_source_by_guid_without_replacing_filters_or_placement
Push-Location xgc
python -B -X utf8 acceptance/m3-mouse/scripts/verify_reference.py --out "$env:XGC_WINDOWS_OUTPUT/reference"
Pop-Location
```

- 三档对照 `field-material` 与 `material`、`field-model` 与 `model`、`field-script` 与 `script`。从 Ground、Fox、Spinner 的字段定位各自的文件。脚本路径应为 `Scripts/Spinner.lua`，不能选中 Components 下的同名文件。返回后原筛选、选择及关闭状态不变。
- 同一 GUID 和同名短路径分别验证。第一次点击后加入搜索顺序靠前的同名音频，再删去两个候选，检查重新解析和缺失反馈。覆盖两次点击处于同一帧、换选中断单击、锁定后反查、右侧停靠与最大化返回。
- 实窗查看 `start`、`located`、`returned` 和 `single`，双击文件名后应只显示 Concrete 资源卡和完整路径，返回后单击应能打开材质选择器。浏览前后核对源工程和副本。

## 视锥剔除检查

从仓库根目录执行。将 `XGC_SAVE_PROJECT` 指向只读的 XGame，`XGC_WINDOWS_OUTPUT` 指向工程外的已有空目录，设置 `RUST_TEST_THREADS=1`。使用真实 GPU 渲染和窗口指针事件。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --lib -- invisible_first_batch_waits_for_a_real_draw visibility::tests
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture occlusion_window_
```

- 对照 1280、1440、1920 的 `scene`、`find`。隐藏 Spinner 的 Scene 与同一帧的 Game 比较机位、提交数量及实体编号。Game 搜索并选中 Spinner。检查 `side` 的搜索行可见，`max` 恢复后仍是同一份采样。清除、关闭与重新打开不改变工程。
- 对照 `batch`、`culled`。两片相距 600 的立方体中，远处一片应被剔除。核对实例逐项计数与渲染统计，再从列表定位远处对象。1280 的 `stale` 在创建对象后禁止定位，撤销后仍须重新取样。另测缓存命中与级联跳过数量、完整编号和关闭窗口后停止播放。

## 添加组件

在仓库根目录准备好 XGame，执行[组件选择回归](../../crates/xgc-editor/src/app/hierarchy_tests/components.rs)。三档 GPU 截图写入系统临时目录下的 `xgc-component-picker`。核对 Fox 的已有组件、搜索 render 和空结果，逐态检查取消按钮连续 24 帧位置不变。关闭后世界数据与历史不变。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_COMPONENT_PROJECT = (Resolve-Path projects/XGame).Path
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy_tests::components -- --include-ignored
```

实窗复用本页的[脚本挂载](#脚本挂载与切场)和[音频绑定](#音频绑定与独立试听)流程。用注册名片段检索并回车，核对保存文件与工程、整包运行结果。脚本和音源使用不同副本。

## 还原实例 LOD

沿用[按实例还原共有字段](#按实例还原共有字段)的环境变量，截图使用新目录，避免与变体写回同名文件互相覆盖。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored prefab_lod_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-agent --test project_authoring
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-cli
python -B -X utf8 xgc/acceptance/m3-apply/models.py --project projects/XGame outputs/ModelSourceCheck
```

- [三档检查](../../crates/xgc-editor/src/app/hierarchy_tests/mixed/prefab_lod.rs)对照 `lod-review`、`lod-restored`、`lod-model`、`lod-model-restored`。核对来源路径、模型和距离。重复项在 `lod-blocked` 中显示如何修正，禁止提交。另测来源失效、不可用模型、近似距离、无限距离和整组失败时不留部分改动。
- Windows 实窗在 XGame 副本里让 #22 的两档依次为立方体 3.25 米、球体 24 米，来源变体反序且立方体为 8 米。展开 **render.lod** 的第一个距离，核对来源为第二行，依次还原、撤销、重做。保存前工程无变化，保存只改展示场景，核对立方体 8 米且球体仍是 24 米。
- 检查 `lod-unavailable` 中不可用内建模型的名称和修正提示。修复来源后收起再展开，核对 `lod-model`。实窗对 #22 还原第一档的平面为立方体，撤销恢复平面，重做并保存。两档距离保持 8 米、24 米。
- [模型引用](../../crates/xgc-agent/tests/project_authoring/model.rs)覆盖网格与 LOD。[两种协议](../m3-apply/models.py)各用独立副本。分别注入未知内建模型、文件缺失、GLB 损坏、glTF 外链缺失，以及预览后 GUID 重复、模型移走、同名替换。每次均须拒绝，核对世界快照、历史和工程文件，修复后重新预览并提交。指定 `CARGO_TARGET_DIR` 时使用绝对路径。
- 协议冲突与独立播放器远近对照见[变体 LOD](../m3-apply/README.md#变体-lod)。

## 按实例还原共有字段

沿用[共有字段与重置](#共有字段与重置)的环境变量。Windows 实窗使用 100% 缩放和新的输出目录，编辑、写盘与故障注入都在副本上执行。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-world --test prefab_field_revert
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored mixed_prefab_ prefab_slot_ prefab_event_
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_prefab_fields.py --bin xgc/target/debug --project projects/XGame --out outputs/PrefabFieldCheck
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_prefab_fields.py --bin xgc/target/debug --project projects/XGame --models --out outputs/PrefabSlotCheck
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_prefab_fields.py --bin xgc/target/debug --project projects/XGame --graph --out outputs/PrefabGraphCheck
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_prefab_fields.py --bin xgc/target/debug --project projects/XGame --events --out outputs/PrefabEventCheck
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_prefab_fields.py --bin xgc/target/debug --project projects/XGame --event-group --out outputs/PrefabEventGroupCheck
```

- 三档对照 `prefab-review`、`prefab-names`、`prefab-restored`。选择 #22–24，位置只标根摆放差异，返回后统一名称，再按来源还原两个子对象。检查层级名称与覆盖标记，撤销两次回到打开时的世界。
- [独立用例](../../crates/xgc-editor/src/app/hierarchy_tests/mixed/prefab.rs)在同名资产与变体间改变来源值，另测无来源、文件损坏、刷新、换选、不同局部值、一次撤销和重开。材质还原测试分别从开和关开始，金属度与粗糙度均只修改指定字段。
- 实窗在 Scene 左上红色柱体周围拖框，打开来源再还原位置。核对预览和未保存操作没有改写文件，保存后只改副本展示场景，检查根和两级子项局部与世界位置。撤销保存验证原姿态，重做保存对比整个场景文件。
- 对照三档 `slot-actions`、`slot-review`、`slot-restored`。三个球体分别来自 Pillar 的三个成员。还原后模型均为 Box.glb，撤销回球体，再撤销回原场景。`--models` 在副本改两个来源，移走 #22 的模型，检查阻止提交时文件未变。放回后刷新，验证一次还原只改变对应子对象，保存、撤销、重做均不移动柱体。
- `--events` 选择 #23，在 [Inspector 事件表](../../docs/user-guide.md#绑定剪辑和编辑事件)核对两条顺序相反的事件，只还原 Land 时间，保存、撤销、重做后读回场景。三档查看 `event-list`、`event-review`、`event-blocked`、`event-restored`。确认前在副本里增加同名事件，检查撤销历史仍为空，修正后重新展开。另测[精确时间、缺项、来源改名](../../crates/xgc-editor/src/app/hierarchy_tests/mixed/prefab_events.rs)和[隐藏事件草稿后从属性栏继续编辑](../../crates/xgc-editor/src/app/hierarchy_tests/models/animation.rs)。
- `--event-group` 框选 #22–24，搜索 `events Land`，核对各自来源，整组还原、保存、撤销和重做。检查 Jump、局部位置、世界位置、模型和来源文件未变。对照三档 `bulk-match`、`bulk-choices`、`bulk-review`、`bulk-blocked` 和 `bulk-restored`。另测[复制值、重置、多语言名称、重名、精确时刻和来源重排后刷新](../../crates/xgc-editor/src/app/hierarchy_tests/mixed/prefab_events/group.rs)。
- [资源测试](../../crates/xgc-editor/src/app/hierarchy_tests/mixed/slots.rs)覆盖坏模型、相同 GUID 下材质内容变化、重复 GUID、音频损坏和清空、剪辑时间与基准姿态、脚本重排、重复项及语法错误。核对拒绝时不改写任何成员，修复后可刷新重试。

## 字段详情与还原

在仓库根目录执行。使用已准备的 XGame，只读截图输出到系统临时目录的 `xgc-inspector`。编辑和冲突用例在临时预制体中执行。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_COMPONENT_PROJECT = (Resolve-Path projects/XGame).Path
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib inspector::tests
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib property_panel_at_three_widths -- --ignored
```

- [面板交互](../../crates/xgc-editor/src/app/inspector/tests/field_details.rs)核对收起、单独展开、重复筛选、调整列宽和复制。还原父节点后检查父子世界位置、撤销、草稿变化和磁盘改值拒绝。
- [项目对照](../../crates/xgc-editor/src/app/inspector/tests/project_parity.rs)核对嵌套动画事件、GUID 来源、单字段还原和 MCP 的提交、保存字节与撤销结果。
- [三档截图](../../crates/xgc-editor/src/app/hierarchy_tests/properties.rs)分别展开 Fox 的根运动、混合状态和 Pillar 的位置，检查完整值、只读提示、目标文件和还原值。保持详情开启复查控件位置。关闭后世界和历史不变。

## 复跑

在空闲的 Windows 图形桌面执行，需要 Python 3.12 和 Pillow。脚本只操作本次启动的编辑器，给每个手势创建新项目副本，输入前检查前台窗口、指针位置和遮挡。默认客户区从屏幕 x=0 开始，双屏可用 `--left 1920` 指定右屏。输出目录必须尚不存在。

```powershell
cargo build --manifest-path xgc/Cargo.toml --locked --offline -p xgc-cli -p xgc-editor
python -X utf8 xgc/acceptance/m3-mouse/scripts/verify.py tmp/mouse-recheck
cargo test --manifest-path xgc/Cargo.toml -p xgc-editor --lib gizmo_tests --locked --offline
```

可用 `--width 1440 --mode rotate` 单独复测一项。
使用已构建的 Windows 发行包时，加 `--bin dist/XGC`。输出目录中的 `results.json` 记录构建、输入、无编辑保存和各手势的结果。截图及保存副本只写入本次输出目录。

## 相机画中画与视锥

在仓库根目录执行。第二组测试需要 GPU 和已准备的 XGame。测试只读打开展示场景，画幅和编辑器机位留在内存里。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- camera_preview:: hierarchy_tests::camera:: wire::
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_CAMERA_OUTPUT = (New-Item -ItemType Directory -Path "tmp/camera-$([guid]::NewGuid())" -Force).FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --ignored camera_preview_matches_game_edges camera_framing_at_three_widths
```

- [镜头与游戏输出](../../crates/xgc-editor/src/app/camera_preview/tests.rs)在不含 HUD 的静态场景中，按同一机位、同一尺寸核对四种画幅的全部 RGBA 字节和四边标记。切到停用机位不能改变游戏相机。修改视角后画面应变化，撤销后恢复原图且可以重做。移除固定的相机组件后预览消失。
- [三档交互](../../crates/xgc-editor/src/app/hierarchy_tests/camera.rs)在 1280、1440、1920 宽度各输出六张图。依次检查 `camera`、`filter` 中的镜头和跟随脚本，`frustum` 中的视锥方向，`aspects` 和 `portrait` 中的画幅选择与竖屏裁切。最后在 `pin` 中确认选中 Spinner 后仍显示 Main Camera。
- 在画面上滚动、从标题左上角内侧 2 像素处右拖，观察机位应保持不动。点击画面返回相机，关闭后从属性重新打开。检查视口尺寸、世界数据、撤销和未保存状态。

Windows 实窗另用 XGame 临时副本。先不改值保存一次，留作序列化对照。搜索 `camera` 回车，查看视锥并固定画面，再搜索 `spinner` 回车。点击预览返回相机，取消启用，撤销、重做，检查保存前文件未变。保存并重开，重复上述操作重新启用。每次对照 `showcase.json`，只应改变 #35 的 `active`、实体版本和场景版本。窗口拉窄后可能保留侧栏宽度，按实窗图钉位置点击。

## 刚体与碰撞范围

在仓库根目录执行。前两组核对形状、属性和编辑历史，最后一组需要 GPU 和已准备的 XGame，仅在内存中编辑。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-sim --lib rapier_world::outline
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- hierarchy_tests::physics:: wire::
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_PHYSICS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/physics-$([guid]::NewGuid())" -Force).FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --ignored collider_controls_at_three_widths
```

- [后端对照](../../crates/xgc-sim/src/rapier_world/outline.rs)在父级旋转、镜像缩放和过期世界变换下，检查五种形状及未知形状。逐轴核对本体尺寸、建体后的世界包围盒与轮廓极值。
- [面板操作](../../crates/xgc-editor/src/app/hierarchy_tests/physics.rs)核对切换刚体、形状、触发器后有效字段和撤销结果。缺少局部变换需主动添加，未知值只提示。半径 0.01 连按下、上键，第一次拒绝零且留在本字段，第二次只增加一步。柱段半高为零的胶囊可预览，负半径圆柱在 Play 前提示实体编号。
- 在 1280、1440、1920 三档各核对八张图。展示场景的 `ball`、`choices`、`capsule` 和 `sensor` 应保留 Bouncer 的球形网格，线框随碰撞形状和触发器切换。隐藏线框，撤销两次后保留重做。再看 `cylinder`、`child`、`ground` 和角色场景的 `trigger`，核对圆柱高 3 m、子级整边长 0.48 m、地面 24 × 1 × 24 m、触发区 1 × 2 × 4 m。

Windows 实窗只操作独立副本。先无改动保存一次作为对照，选展示场景的 #17，属性搜索 `physics`，将球体切为胶囊并聚焦范围。撤销、重做，核对保存前磁盘不变。保存并重开后切回球体，重复验证。每次只应改变 #17 的 `physics.body.shape`、实体版本和场景版本。

## 登记原生插件

沿用[场景显隐与拾取锁](#场景显隐与拾取锁)的串行、XGame 和截图目录设置，使用已生成示例 DLL 的工程，不传运行授权。三档独立新建空白工程，仅复制示例描述和 DLL。复核 `menu`、`pairs`、`review`、`right`、`registered`、`reopen`，尤其是 720 高度的菜单首尾。登记前清单不变，登记后添加旋转组件并保存重开，无授权仍拒绝 Play。另测替换、缺失、重试、组件编号冲突和保留草稿历史。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored native_registry_
```

三档检查 `target`、`missing-target`、`usage-target` 和 `unregistered`。先评审 example，隐藏窗口后新增排序更靠前的 alternate。找回窗口，核对宿主报告仍来自 example，再停靠到右侧重扫。移走原描述后不应出现登记动作。放回文件再评审，清单应只登记 example。检查引用后解除登记，四个文件仍在。另测切换布局时保留同版本报告、替换文件后撤销报告，以及文件名含多个 .json 时回到原配对。

## 插件移除评审

按[登记原生插件](#登记原生插件)配置测试，使用独立临时项目。三档 `blocked`、`used`、`kept` 复核停靠位置、对象 ID 和引用来源，点击禁用按钮仍保留登记。`free`、`removed` 检查解除登记后清单与文件。检查后再改另一场景、新增预制体或破坏场景文件，确认时应列出新阻断项，恢复后可以重查。另查变体操作、草稿、重做和场景剪贴板。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored native_removal_
```

## 原生插件宿主检查

按[登记原生插件](#登记原生插件)配置测试，在 Windows 上用 rustc 生成缺少直接依赖和描述符入口的测试库。工程内放置同名依赖文件，三档 `missing-bottom` 和 `missing-side` 仍须显示缺失。换回真实示例后，`sample-bottom` 和 `sample-side` 应显示描述符入口与系统库。另查损坏映像的报告复制、重新扫描清除旧结果和 Play Log 的 Imports 页。全程不加载 DLL，不改变登记。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored native_host_ play_log_and_source_at_three_widths
```

## 插件来源与启动授权

在 Windows 仓库根目录执行。第一组用无法装载的库文件验证检查器。第二组需 GPU 和已准备的 XGame，仅在已核实本机样例构建来源时使用该构建留在项目外的授权。不要从待检查的工程生成许可。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- project_plugins:: field_details::
$env:XGC_EDITOR_PLUGIN_SAMPLE = (Resolve-Path projects/XGame).Path
$env:XGC_EDITOR_PLUGIN_TRUST = (Get-Content -LiteralPath xgc/target/release/xgame-plugin-trust.txt -Raw).Trim()
$env:XGC_PLUGIN_OUTPUT = (New-Item -ItemType Directory -Path "tmp/plugin-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --ignored plugin_inspector_at_three_widths
```

- [检查器回归](../../crates/xgc-editor/src/app/inspector/tests/project_parity/project_plugins.rs)用两个同前缀的插件检查声明归属，替换另一插件的库后主动核对须指明出错文件，恢复文件后再核对。核查长路径和拒绝原因复制、无引用、失去选择、步长、默认值、撤销和 MCP 保存一致性。
- [三档 GPU 测试](../../crates/xgc-editor/src/app/hierarchy_tests/native_play.rs)在 1280、1440、1920 宽各留五张图。未授权时核对 `spinner`、`field`、`source`，按 `Esc` 后两栏筛选、字段展开和位置不变。给测试窗口传入样例授权后核对 `bobber` 和 `located`，选择应由 #8 切到 #9，当前值为 0.60 m 和 0.50 Hz。全程不进 Play，逐文件比对工程内容和修改时间。
- 实窗只在独立副本打开 `scenes/components.json`，不传授权。选 RustSpinner，点插件行空白处，重新核对、查看原因，按 `Esc` 返回。再打开并从浮动组件定位 RustBobber。此时点 Play 应提示缺少授权。各步检查测试进程模块列表中没有 `behaviors.dll`，关窗后复核场景与插件文件未变。
- 另取副本，先无改动保存以便对比。从相同入口定位 #9，点击幅度后按一次向上键，确认并打开插件详情。核对声明默认值后返回，撤销、重做、保存、重开。实际值应为 0.65 m，频率不变。整份场景只允许幅度和实体、场景版本变化。

## 粒子编辑与独立预览

在仓库根目录运行。第二组需要 GPU 和准备好的 XGame。执行前后逐文件比对项目内容和修改时间，截图输出目录放在项目外。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor -p xgc-sim -p xgc-world --lib -- particles:: particle_components::
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_PARTICLE_OUTPUT = (New-Item -ItemType Directory -Path "tmp/particles-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --ignored particle_preview_at_three_widths
```

- [面板回归](../../crates/xgc-editor/src/app/hierarchy_tests/particles.rs)检查寿命端点、透明度为零时的线性颜色、相邻大整数种子、形状与混合、原文显式应用、世界变换缺失和撤销。手写配置有未知字段、越界值或语法错误时，禁止用扩展控件覆盖。拖动到起点、单步、切换选择和进入 Play 时检查当前帧、存活数和预览清理。
- 在 1280、1440、1920 宽各核对 `smoke` 和 `torch`。以展示场景两个混合方式不同的发射器为参照，独立模拟整场的粒子系统 120 步。每个对象两次定位至 2 秒，逐个比对四边形位置、半边长、颜色、混合和顺序。确认聚焦按钮与视口矩形稳定，`-color` 图能看到起止色，`-stop` 图中没有粒子。场景、撤销栈和游戏粒子均不变。
- Windows 实窗只操作副本。先无改动保存作为基准，层级搜索 `Smoke` 后回车，预览、暂停、聚焦、重播。属性搜索 `blend`，将透明改为叠加，撤销再重做。保存前副本文件不变，保存后只允许 #34 的配置中混合方式和实体、场景版本变化。重开检查混合方式，并确认预览不会自行启动。

## 粒子寿命曲线

沿用[独立预览](#粒子编辑与独立预览)的环境和命令，最后一行改用 `-- --include-ignored particle_curve_`。在 [Inspector 回归](../../crates/xgc-editor/src/app/hierarchy_tests/particles/curves.rs)中输入原文草稿，变动底层配置，检查拒绝覆盖、切换选择找回和撤销后应用。重复时间、逆序、未知字段、越界值均须拒绝。空数组应可编辑。

三档从属性栏打开 Particle Curves，在寿命中点插入关键帧并拖至 40%。检查 `smoke-curve` 与 `torch-curve` 的曲线和实际粒子，对照整场模拟第 120 帧，再核对 `side`、`max`、`menu` 的切换和找回。测试须覆盖拖动取消、来源变动拒绝提交、单次撤销、另存临时场景后重开。原工程逐文件只读核对。

## 曲线与时间轴拖动

在根目录沿用[粒子预览](#粒子编辑与独立预览)的串行环境，使用空输出目录。不同测试会输出同名截图，按下表每行分别设置 `XGC_WINDOWS_OUTPUT` 和 `XGC_PARTICLE_OUTPUT` 到该行的独立目录。用例名接在 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture` 后。

| 操作 | 用例筛选 | 核对项 |
|---|---|---|
| 粒子改键 | `particle_curve_` | 按下后立刻移动仍选中原键。松开后同帧移走，保存和撤销采用松开位置。失焦或 Esc 不写入。对照第 120 帧粒子 |
| [过场](#过场时间轴) | `timeline_cutscene_` | 松开后回到旧刻度，新增事件仍在松开帧，单次撤销移除事件 |
| 动画定位 | `animation_sheet_fox_scrub`、`transform_clip_release_` | 标尺、变换曲线按松手时刻定位，靠近已有键时吸附 |
| 灯光 | `light_check_camera_pair_and_mouse_area` | 对照有灯和去灯画面中的同一选区，核对区域像素和受影响像素 |
| 波形 | `audio_range_changes_only_preview`、`audio_range_drag_at_three` | 正反向拖动保留半秒选段，试听不改绑定 |
| 混音器 | `distance_preview_mouse_and_recovery` | 试听增益对应松手距离，重新使用场景距离可恢复 |
| Profiler | `profile_range_frames_and_modules` | Shift 反向框选保留整个范围，峰值和前后步进不越界 |
| Display Trace | `profile_display_compare_with_missing_outputs` | 先按[实窗呈现记录](#实窗呈现记录)放入同批 `probe.json`。由末帧拖至首帧后移回，仍显示首帧。缺样与读取失败后保留上份记录 |

Windows 100% 缩放使用[实窗脚本](scripts/verify_chart_release.py)，指定尚不存在的输出目录，检查事件落帧、保存、撤销与重做，以及原工程逐文件摘要。

```powershell
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_chart_release.py --bin xgc/target/debug --project projects/XGame --out outputs/ChartReleaseCheck
```

## 过场时间轴

在根目录使用[粒子预览](#粒子编辑与独立预览)的只读工程、串行环境和项目外输出目录。执行下列测试。

```powershell
$env:XGC_WINDOWS_OUTPUT = $env:XGC_PARTICLE_OUTPUT
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-host --test cutscene -- --nocapture
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture timeline_cutscene_
```

- [游戏回归](../../crates/xgc-host/tests/cutscene.rs)逐步比对相机号、粒子数和角色位置。正常结束及第 0、2、3、5 帧跳过都应只保存一次。暂停回调请求恢复不能提前读取事件。相机丢失应恢复原机位且不能结算。
- [窗口回归](../../crates/xgc-editor/src/app/hierarchy_tests/cutscene.rs)在内存中给展示场景增设近景相机。三档从菜单打开 Timeline，拖动至 72 帧，添加镜头、爆发和事件。检查 `first`、`cut`、`side`、`max`、`skip` 的取景，对照 Game 尺寸与独立粒子系统的全部输出。重播和跳过均不进入 Play，不改场景和活动机位。将副本保存到临时目录，重开核对整条轨道。另测撤销到初始世界。

## 创建 HUD 控件

按[画布复验](#hud-画布与六语排版)准备环境，另将 `XGC_WINDOWS_OUTPUT` 指向截图目录。三档临时空场景用层级树连续新建面板、文字、两个按钮。核对 `menu`、`canvas`、`test` 和两张 `focused`，依次按 Tab 和 Enter，确认两次激活的目标与焦点框一致。另查图片、切换画幅、保存重开、单步撤销和重做。多选、清单损坏、没有可用空位及预制体关联成员均不能改动场景。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored hud_create_
```

## HUD 字号预览

按[画布复验](#hud-画布与六语排版)准备 XGame 与 GPU。检查三档 `normal`、`choices`、`large`、`probe`、`narrow` 与 `restored`。以独立加载、只在内存放大字号的工程作为基准，比较 150% 各译文、试按与竖屏的游戏纹理，再回到 100%。另查放大溢出、原大显示、拖动和试按的场景光照、相近字号的字距。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored hud_scale_ hud_canvas_at_three_widths
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --lib -- fractional_hud_size
```

## HUD 焦点顺序

设置 `XGC_WINDOWS_OUTPUT` 为截图目录，GPU 串行执行。核对三档 `before`、`after`、`tab`、`down`。把第二个创建的按钮 Inventory 提到首位，重进试按后 Tab 应先选上方 Inventory，下箭头移到 Continue。另查首尾禁用、保存重开、撤销重做、自动顺序、隐藏和禁用项原值、父级裁剪与越界过滤。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-world -p xgc-sim -p xgc-editor --lib --test hash --test ui -- --include-ignored hud_order_ ui_tab_index_ ui_focus_ inspector_mixed_builtin_field_help
```

## HUD 画布与六语排版

在仓库根目录运行。第二组需要 GPU 和准备好的 XGame。把截图放在项目外，运行前后检查工程所有文件的内容与修改时间。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- hud::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-player --lib -- localized_hud::
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_HUD_OUTPUT = (New-Item -ItemType Directory -Path "tmp/hud-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --ignored hud_canvas_at_three_widths
```

- [手柄回归](../../crates/xgc-editor/src/app/hud/handles/tests.rs)在中间有普通实体的父链上检查裁剪、遮挡和隐藏。按住 Shift 拆分锚点，当前画幅矩形不变，父框两轴增加 200 像素后子项宽高各增加 100。失焦、改选、修订改变均不能提交旧手势。
- [面板回归](../../crates/xgc-editor/src/app/hierarchy_tests/hud.rs)检查添加布局、撤销、单份静态文字、词条错误、文字溢出和父级裁剪。三档 GPU 测试打开 `showcase` 的 HUD.Title，依次点六个语言行，用独立渲染器重新读取工程键位和词条，把静态游戏纹理与编辑画布底图作逐字节比对。语言代码命名的截图包含编辑框，检查框外手柄和换行。切换时视口、原始世界、撤销栈不变。
- `drag` 图中位置从 (40, 34) 移到 (68, 42)，松手前世界不变。一次撤销后拖右边将 308 像素缩到 92，`overflow` 应指出溢出。再撤销并拖锚点到父框中心，`anchored` 的偏移改变但标题原位不动。取消新拖动保留重做。点击提示文字后查看 `actual` 的默认按键和 `vertical` 的 720 × 1280 游戏画面。动态文案、改键和实际点击另按[六语界面](../README.md#六语界面)复验。
- Windows 实窗只操作临时工程副本。无改动保存一次作为对照。搜索 `Title` 后回车，打开画布，在 **Game text** 选择 `ru` 并点 **1:1**。改选提示文字再选回标题，向右拖 12 像素、向下拖 4 像素。检查画布、撤销与重做。保存前文件不变，重开后 #27 的两组偏移为 (28, 14)、(336, 44)，对照场景仅允许这两处和实体、场景版本改变。

## 工作窗口

跨会话开发先看[编辑器窗口交接](编辑器窗口交接.md)。

在仓库根目录执行。第二组需要 GPU 和[准备好的 XGame](../../../README.md#编辑项目源码)，使用未传入插件授权的编辑器检查拒载说明。导出入口只检查表单和拦截，发布验证另行执行。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- docked_windows projects:: project_copy:: play_diagnostics::
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/windows-$([guid]::NewGuid())").FullName
$env:XGC_PLAY_OUTPUT = $env:XGC_WINDOWS_OUTPUT
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --ignored docked_windows_at_three_widths play_log_and_source_at_three_widths
```

- 按[工作窗口操作](../../docs/user-guide.md#工作窗口)检查三档的 `dock-*`。打开偏好后可创建对象和撤销。移到右侧，搜索 Exposure，值列齐头、长值可复制，切回属性栏再打开仍有搜索词。检查 `dock-split` 的资源查找、四个引用操作和日志搜索，可分别输入不同内容。
- 从构建窗口进入场景列表，输入多语言名称，切回构建。未提交的顺序或名称必须阻止导出、换工程和直接退出。回到场景列表应保留输入。取消后核对清单。目录冲突保留原文件和撤销历史。
- 对照 `line`、`trust`。源码高亮第 37 行，左侧列表可操作，停止后保留记录，清空后关闭详情。查看插件帮助不得授予运行权限。复验前后核对源工程每个文件的修改时间和内容摘要。

## Windows 构建配置

从仓库根目录按[Windows 导出](../../docs/user-guide.md#导出-windows-独立游戏)操作。三档复验用已准备且含原生插件的 XGame，不提供插件授权。实际构建只在无插件临时工程中执行。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/build-profile-$([guid]::NewGuid())").FullName
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor -p xgc-cli -p xgc-player --bins
$env:XGC_PLAYER = (Resolve-Path xgc/target/debug/xgc-player.exe).Path
$env:XGC_EXPORT_CLI = (Resolve-Path xgc/target/debug/xgc.exe).Path
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture build_profiles_ build_profile_jump_ game_export_ docked_windows_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-cli --test native_project_check -- --include-ignored --nocapture game_export_
```

- 三档检查 `overview-*`、`edited-*`、`profile-side-*`、`order-side-*` 和 `denied-*`。切换、隐藏和找回草稿，核对无授权时未启动导出，源工程保留全部文件摘要与修改时间。
- 临时工程检查配置覆盖的入口与实际登记不同、版本或图标无效、父目录越界、保存冲突和导出进程收到过期配置。体检后不应出现输出目录。
- 首次导出使用临时绝对路径，第二次使用配置目录。损坏输入文件重试，核对旧程序、清单和内容包。修复后改版本再导出，检查 `report-*` 中的程序变化、启动结果和前后包身份。另用 CLI 迁移成品并运行 `--verify`。
- `dependencies-*` 列出所有登记场景、输入和插件。右侧停靠时启动体检，切回 Inspector 再找回结果，核对 `references-*` 第一行的地面材质与原始 GUID。另用临时工程破坏模型引用，结果应标记 **Failed at Check**、对应文件、实体、字段与缺失路径，不能展示发布成功。普通命令行输出不夹带窗口进度。
- 从已解析的 Concrete.mat 点 **Locate Field**，对照三档 `field-*`，属性栏应定位展示关 #12 的材质。另从缺失模型打开 **Broken reference**，锁定其他对象时保持选择，报告过期或文件已补回时要求重查。跨关先取消，核对草稿及撤销，再保存打开，核对目标关和字段。

## 手柄监视

从 `xgc` 设置 `XGC_SAVE_PROJECT` 指向只读 XGame，`XGC_WINDOWS_OUTPUT` 指向新目录。运行 `cargo test -p xgc-editor --lib -- --include-ignored --nocapture controller_monitor`。三档查看底部和右侧 [Controller Monitor](../../docs/user-guide.md#手柄输入)。断开时只报连接状态，不应出现实时数值。用临时项目核对输入表损坏后旧绑定消失，修复后可重新加载。单元测试用确定的整数样本校验两个模式、死区和断开。

实机另跑 `cargo test -p xgc-host --features editor-window --lib -- --include-ignored --nocapture pad_xinput` 核对设备槽。在[手柄路线](../dawnline/README.md#手柄输入)生成的副本中推左摇杆、按 South、缓慢提升扳机，核对 MoveX 和 Jump。失焦后不显示读数，返回再拔插应自动重新检测。本机四槽为空，实物操作待验。

## 工程输入表

在 `xgc` 目录设置 `XGC_WINDOWS_OUTPUT` 为新的输出目录，运行 `cargo test -p xgc-editor --lib -- --include-ignored --nocapture input_author_`。按[制作工程输入表](../../docs/user-guide.md#制作工程输入表)核对 1280×720、1440×900 和 1920×1080 的底部、右侧及冲突提示。将 Jump 设为 Gameplay，Use 设为 Always，两个动作同时绑定到 South 应提示共用。切换 Use 至 Paused Menu，确认提示消失，两个下拉框均完整可见。再将 Use 改成 East。创建文件时原清单保持不变，保存并重开 Play 后，核对两者的范围和按键，再跑[暂停切换](../dawnline/README.md#游戏内输入范围)。另验重名、同名元数据、非法路径、来源和新文件在确认前被改写、放弃与继续编辑。 右侧停靠后拖宽 Hierarchy 60 点，点击 View 中心偏右 8 点，必须展开 Reset View 菜单。用同一命令把筛选词换成 `preview_boundary_`，验证暂停状态下将 Scene 与 Game 分隔线向上拉 80 点、双击恢复等分，步数不变。

## 工程设置

从仓库根目录运行。按[工程设置](../../docs/user-guide.md#工程设置)操作，确保独立播放器和同目录 CLI 都是当前构建。按本机实际位置替换路径。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/project-settings-$([guid]::NewGuid())").FullName
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor -p xgc-cli -p xgc-player --bins
$env:XGC_PLAYER = (Resolve-Path xgc/target/debug/xgc-player.exe).Path
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture projects::settings:: docked_windows_
```

- 对照三档 `read-*`、`name-*`、`graphics-*`、`quality-*` 和 `right-*`。在 XGame 改动色调映射后只隐藏再取消，检查 `hidden-*`、`recovered-*` 以及全部源文件的修改时间、内容摘要。
- 仅在临时工程保存。验证改名不修改游戏身份，另一会话领号不丢失。工程和场景列表各留一份草稿，分别从底栏找回。尝试换工程、导出和退出。另一会话改变清单时拒绝写入，显示英文提示并保留输入。
- 对照提交前后游戏相机纹理。在临时工程打包，源码目录与整包各交给独立播放器，回放一帧并核对像素。
- 三档检查 `bindings-*`、`folders-*`、`physics-*`、`filtered-*` 和右停靠的 `*-side-*`。浏览已显式填写的全通掩码和空着色器目录，切组后应无草稿。仅改画面后回读，这两项保持原值。
- 预览后破坏输入映射，提交须拒绝并保留草稿。修复后提交，重开 Play 核对动作、负轴和双向碰撞许可。用两个目录里的同名脚本验证调序和移除，检查重复、越界目录不会提交。另用临时工程整包回读动作、物理层和搜索路径。

## 场景工具偏好

从仓库根运行，按[场景工具偏好](../../docs/user-guide.md#场景工具偏好)检查底部和右侧。原生脚本要求 Windows 100% 缩放，将程序路径换成本机编译位置。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/tools-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored personal_tools_ workspace_hotkeys_ workspace_layout_ snapping_a_translation
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor --bins
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_tools.py --bin xgc/target/debug --out "$env:XGC_WINDOWS_OUTPUT/native"
```

- 核对三档 `snap-*`、`navigation-*`、`keys-*`、`side-*` 和 `saved-*`，检查分组、禁用的已用字母和底栏反馈。改移动步长后用真实指针事件拖手柄。检查反转与速度只改变编辑观察机位。
- 在设置搜索中输入快捷键，不得切换工具。实窗脚本隔离用户目录，跨进程检查旧键、新键和返回移动后的工具栏。核对编辑器没有改写源工程或展示副本。
- 默认值先在会话内生效。回读重复键配置或写入被占用的路径时保留现有设置，修复后重试。

## 拖动窗口与视图标题

按[个人布局](#个人布局)准备好 XGame、同级的 Dawnline 和项目外截图目录。在仓库根目录执行。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored resize_guard_ left_dock_ dock_edges_ independent_tabs_ preview_boundary_ resident_panels_ view_close_
```

- [分隔线与失焦](../../crates/xgc-editor/src/app/hierarchy_tests/edges/resize.rs)逐档核对 `drag-protected`、`draft-start`、`panel-resizing`、`panel-cancel`。拖动 Hierarchy 时按 Delete 保留 Hood，Scene List 收窄 30 点后取消，选择和场景名草稿保持。另验底栏、右栏和反向左右分屏，在 `split-start`、`split-resizing`、`split-cancel` 核对比例和暂停步号。最后一次移动和松手同帧，再移开指针，`split-released` 应与拖动 62 点的视口矩形一致。单击不移动，双击等分。用临时关卡检查拖动及松手时保存不写盘，松手后重新按键可保存。失焦同帧放下不得移动页签、改变父级或替换音源，恢复焦点后可重试并撤销。
- [三个工具区](../../crates/xgc-editor/src/app/hierarchy_tests/edges/left.rs)对照 `left-target`、`left-tool` 和 `left-resized`。Scene List 拖到左侧后向内收窄 30 点，将 Project Settings 放到右侧，底部保留 Editor Preferences。比对 `three` 和 `three-loaded` 的视口及活动工具。在 `three-paused` 单步，切回 `tree-back` 时游戏帧和输入焦点不变。窄屏另验场景排序后取消、定位资源并返回，核对三组内容与场景名草稿。
- [分别关闭和找回](../../crates/xgc-editor/src/app/hierarchy_tests/edges.rs)在选中 Scene 页签时只关该页，保存布局并重新启动编辑会话，确认没有残留 Scene 页签。再找回 Scene，关闭未选中的 Game。三档核对 `split-close`、`game-only`、`scene-back`、`scene-only`、`both-back`，反复开关均不推进暂停帧或抢走键盘。
- [菜单回归](../../crates/xgc-editor/src/app/hierarchy_tests/projects/panels.rs)在三档外另测 960×600 和 1280 宽的 600、679、680 三种高度。对照 `window-宽x高.png`，首尾行完整，点击原按钮能收起。重开后从最末行把 Play Log 停到下方，再从首行打开 Game，世界数据应保持原样。
- [交互回归](../../crates/xgc-editor/src/app/hierarchy_tests/edges.rs)用真实鼠标事件将 Scene List 草稿拖到空的右侧工具区再返回。按 Esc 取消不换区。检查四个常驻面板都能直接拖动，重排与重启另按下节复核。
- Dawnline 暂停后单步。三档查看 `right-target`、`right`、`bottom-target`、`bottom`、`home-target` 和 `home`，选中对象和运行步号不变。再查看 `to-joined`、`joined`、`to-side`、`side`、`to-below` 和 `below`。1280 档不提供并排落点，从 Scene 页签恢复上下分屏。另两档从 Game 页签并排，1440 档拖左侧 Scene 标题到上方，1920 档拖右侧 Game 标题到下方。两边都要保留拖动入口。每次松手都核对游戏纹理和输入焦点。
- 继续把下方的 Game 拖到上方，对照 `to-above` 和 `above`。再向左拖，检查 `to-left` 和 `left`。默认 1280 宽度不显示左右落点，松手仍在上方。1440 和 1920 宽度应调到左侧，点击游戏图像才可收取输入。检查 `stop-order` 恢复进入 Play 前的分屏与世界，分隔线另测暂停拖动后直接停止。交换两种顺序、保存重开、收窄窗口改用页签再拉宽，方向与分隔比例不能丢失。

- [主键松手用例](../../crates/xgc-editor/src/app/hierarchy_tests/edges/resize/release.rs)把释放和下一次移动合在同一帧。上沿松手后移到中央不合并，拖 Scene List 到页签左半边后移到右栏仍保留草稿与插入位置。空白处松手后经过父节点或音源不写入，反向操作只产生一条可撤销命令。另测副键、Esc、移出后返回和首次移动前失焦。

在 100% 缩放的 Windows 桌面上，使用[分隔线实窗脚本](scripts/verify_dividers.py)启动独立的 1280×720 后台窗口。脚本只给本次测试进程投递消息，不移动系统鼠标。核对 `moving` 和 `protected` 中的蓝线与 Hood 选区、`restored` 与 `before` 的视图区像素、`released` 和 `side` 的最终位置。退出后检查 Dawnline 原件和隔离副本，输出目录须为新目录。第二轮加 `--compact`，对照 `left` 和 `slim` 收窄侧栏，直接拖动 Game 标题并保存。检查 `right` 与 `reopened` 的分隔线及视图像素。

```powershell
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor --bins
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_dividers.py --bin xgc/target/debug --out "$env:XGC_WINDOWS_OUTPUT/dividers"
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_dividers.py --compact --bin xgc/target/debug --out "$env:XGC_WINDOWS_OUTPUT/compact"
```

在 100% 缩放且至少 1920×1080 的 Windows 桌面上，用[双视图实窗脚本](scripts/verify_view_order.py)读取以上操作生成的三份 `order-宽度.json`。另加 `--tools` 读取 `three-宽度.json`，检查三个工具标题和左侧分隔线。每档用相同个人布局启动两次，核对左上角活动视图、分隔线和整窗像素，检查工程原件和副本的摘要及修改时间。输出目录须为新目录。

```powershell
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_view_order.py --layouts $env:XGC_WINDOWS_OUTPUT --out "$env:XGC_WINDOWS_OUTPUT/order-windows"
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_view_order.py --tools --layouts $env:XGC_WINDOWS_OUTPUT --out "$env:XGC_WINDOWS_OUTPUT/tool-windows"
```

## 工具页签检索

按[拖动窗口与视图标题](#拖动窗口与视图标题)准备工程和输出目录。运行[多页签回归](../../crates/xgc-editor/src/app/hierarchy_tests/projects/overflow.rs)后，在 Windows 桌面 100% 缩放下执行[实窗验证](scripts/verify_tab_strip.py)，输出使用新目录。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored crowded_tabs_ window_menu_keeps_keyboard
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_tab_strip.py --layout "$env:XGC_WINDOWS_OUTPUT/crowded-1280.json" --out "$env:XGC_WINDOWS_OUTPUT/tabs-native"
```

三档核对 `crowded`、`search`、`prefs`、`draft-result`、`return` 和 `bottom`。二十个工具只用一行，搜索偏好后再找回带草稿的 Scene List，关闭被拦截，跨区移动后仍可取消。拖动时悬停箭头，分别验证取消和跨页插入。按组测试快捷键，输入框和游戏持有焦点时不截键。对照 `paused`，单步后检索 Project Settings 不增加模拟步数。实窗另验输入场景名、首尾切换、无匹配后重试、键盘选中、保护与取消，重开不写工程和个人布局。

三档对照 `selected`、`protected` 和 `dismissed`。选中 Hood 后展开 Window，按 Delete 和 E，场景、选区和变换工具都应保留。按 Esc 只收起菜单。实窗对照 `menu`、`delete`、`closed` 的高亮行和关闭菜单后的 Inspector。搜索无结果及命中多项时按回车，再输入字符应接着筛选。另验 View 菜单，以及菜单关闭后 E 可再切换工具。

## 个人布局

从仓库根目录执行，按[布局操作](../../docs/user-guide.md#个人布局)复核。原生脚本要求 Windows 100% 缩放，将程序路径换成本机编译位置。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/layout-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored workspace_layout_ independent_tabs_ docked_windows_ resident_panels_ hierarchy_tests::projects::feedback::
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor --bins
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_layout.py --bin xgc/target/debug --out "$env:XGC_WINDOWS_OUTPUT/native"
```

- [工作区复验](../../crates/xgc-editor/src/app/hierarchy_tests/projects/feedback.rs)检查压缩路径复制、撤销和删除不可用、开始试玩和暂停前的单步提示。检查三档 `menu-*`、`level-*`、`closed-*`、`picked-*`。连续开合资源栏五次，点击 Spinner 并切到右侧属性，应看到同一对象且视口仍在。快速换行不会聚焦，双击同一页签才放大，重复双击恢复。
- 核对三档 `debug-*` 的场景、游戏、资源与日志，检查 `layout-*` 的分类和命令。改场景顺序后切换、重置，找回草稿并取消，清单应逐字节不变。
- 对照 `tabs-*`、`split-*`、`max-*`、`restored-*`、`right-hidden-*`、`reopen-*`、`together-*` 和 `paused-max.png`。带场景名输入跨区拖动，检查左右插入、单窗放大恢复、关闭保护和底栏找回。保存后在 960 点窗口启动，再拉宽确认原分区和顺序。工具放大时按 1/60 秒推进，暂停后单步，两次各增加一步。
- 对照三档 `columns-*`，1920 档检查四列和双视口，其余两档保留上下分区。拖动空日志分隔线，临时脚本报错后从窄列打开源码，返回定位实体。检查资源和日志搜索词在打开、收起工具后仍然独立。
- 对照三档 `menu-tree-*`、`tree-*`、`inspector-*`、`maximize-*`、`assets-*`、`log-*` 和 `log-side-*`。在默认位置与页签内分别放大，确认原选中对象及搜索仍在，文本框输入空格不放大窗口。资源与日志移到同组后用底栏轮换，保留两条不同查询。窄栏 Lua 源码应能返回原记录并定位对象。
- 原生脚本在隔离目录连续开四个进程，比较场景、游戏和日志所在区域。重启与手动恢复应重现调试布局，临时重置不能改写个人文件，显式保存重置结果后再次启动应恢复默认分区。最后保存层级在右、属性在下的布局，重开并重置，对照 `arranged.png`、`panels.png` 和 `panels-reset.png`。
- 检查宽屏保存后在窄屏打开、无配置、内容截断、比例越界、文件过大和目录不可写。失败应有提示，修复后可直接重试。复核 XGame 所有文件的修改时间及内容摘要。

## Scene 与 Game

从仓库根运行，先构建独立播放器。用[双视图操作](../../docs/user-guide.md#scene-与-game)复查 `dual-*`、`play-*` 和原生实窗。命令中的 `xgc/target` 按本机 Cargo 输出位置替换。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor -p xgc-player --bins
$env:XGC_PLAYER = (Resolve-Path xgc/target/debug/xgc-player.exe).Path
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/game-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture game_window_ log_search_does game_view_cost
Push-Location xgc
python -B -X utf8 acceptance/m3-mouse/scripts/verify_game_view.py --out "$env:XGC_WINDOWS_OUTPUT/native"
Pop-Location
```

- 在三档 XGame 展示场景中检查 #16 的手柄不进入游戏画面。检查两个纹理独立、居中、互不遮挡，原工程的文件内容和修改时间不变。没有插件授权时只预览，不从工程清单获取授权。
- [GPU 回归](../../crates/xgc-editor/src/app/hierarchy_tests/game.rs)用无插件的临时关卡对照独立播放器的三步世界哈希与完整 RGBA。按固定时间检查 Lua 计数、暂停单步、转动视角和停止恢复。另在无相机场景切换竖屏、缩放，检查按钮、黑边和日志搜索时的按键释放。
- [实窗复验](scripts/verify_game_view.py)仅操作新进程，将展示关的相机、地面和 Spinner 提取到隔离副本。比较两个画面在单步前后和停止前后的像素，核对脚本与世界文件。

## 编辑器语言与按钮交互

在仓库根目录执行。最后一条需要 GPU 与[准备好的 XGame](../../../README.md#编辑项目源码)。对照[操作步骤](../../docs/user-guide.md#测试-hud-按钮)，核对截图前后工程文件哈希和修改时间。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-asset --lib -- partial_catalog
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- hud_buttons:: hud::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-player --lib -- localized_hud::
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_HUD_OUTPUT = (New-Item -ItemType Directory -Path "tmp/hud-button-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --ignored hud_button_and_english_preferences_at_three_widths
```

- [编辑器回归](../../crates/xgc-editor/src/app/hierarchy_tests/hud_buttons.rs)在临时目录创建混合语言节点，保存到非英文文件名，重开并搜索。验证禁用交互、显式添加组件和一次撤销。[命中检查](../../crates/xgc-editor/src/app/hud/probe.rs)对照父级裁剪、上层遮挡和实际命中。
- 逐档查看 `languages`。在 **Preferences** 里展开 **Language**，唯一选项为 **English**。选择并关闭，检查 **Test Input** 的命中区、Tab 顺序和脚本入口。按下后拖出应取消，点击、Tab、回车和空格应指向 #31。打开脚本选择器后取消，退回布局再返回场景，不能启动 Play、产生撤销记录或改动场景。
- [播放器回归](../../crates/xgc-player/src/window/localized_hud.rs)用原场景的 HUD 和脚本验证两次 Tab 均选中按钮。点击内部计数加一，点击右侧外部计数不变，回车与空格各加一。[词条回归](../../crates/xgc-asset/src/localization.rs)检查部分译文的回退、按键和参数校验。

## 模型和子树聚焦

按[源码项目说明](../../../README.md#编辑项目源码)准备好 XGame，在仓库根目录执行。第一条测试覆盖模型尺寸、不同宽高比、无网格的父级和重做历史。第二条需要 wgpu，向真实编辑器面板注入 egui 键鼠事件，独立于上面的 Windows 实窗拖动验收。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_FOCUS_PROJECT = (Resolve-Path 'projects/XGame').Path
cargo test --manifest-path xgc/Cargo.toml --locked --workspace --lib app::navigation::
cargo test --manifest-path xgc/Cargo.toml --locked --workspace --lib focus_shortcut_and_double_clicks_match_at_three_widths -- --ignored
```

[交互测试](../../crates/xgc-editor/src/app/hierarchy_tests/focus.rs)只读打开 `showcase`，在上述三档窗口中依次测试 Fox（25）、Pillar（22）和 Top（24）。每次从 Home 机位开始，按 F、双击层级行、双击模型应得到同一机位。逐一核对目标边界、三轴手柄、世界数据和编辑状态。在 `$env:TEMP\xgc-focus` 查看九张 `focus-宽度-实体号.png`，确认 Fox 从鼻尖到尾巴完整入画，Pillar 包含三层，Top 能单独放大。

## 从空目录到两个场景

在仓库根目录执行。第一组[编辑器回归](../../crates/xgc-editor/src/app/hierarchy_tests/projects.rs)覆盖新建、打开、最近工程、重定位、切换草稿、同名文件、跨窗口修改与编号水位。新建后给实体挂载 Lua，检查方向和跳跃，再只改键位文件，重开验证原键失效、新键生效。[组包回归](../../crates/xgc-cli/tests/native_project_check/localization.rs)核对六语键名、重绑和缺文件时的旧包保护。第二组需要 GPU 和[已准备的 XGame](../../../README.md#编辑项目源码)，从只读加载的示例窗口开始，在三个独立空目录里操作按钮和输入框，保存两关、调整顺序、Play 并重开。检查 `$env:XGC_WINDOWS_OUTPUT` 的三档截图。

[新建回归](../../crates/xgc-editor/src/app/hierarchy_tests/projects/creation.rs)覆盖目标原先非空和请求保存时被占用。复核原场景逐字节未变、撤销仍可用、用户文件无变化。检查三档 `new-blocked`、`new-picker`、`new-bottom`、`new-side`、`new-max`，验证选子目录后能输入多语言名称，切换、关闭并找回窗口后创建结果与预览相同。

[最近工程回归](../../crates/xgc-editor/src/app/hierarchy_tests/projects/recent.rs)用三个同名目录和一个失效路径核对三档 `recent-all`、`recent-filter`、`recent-side`、`recent-max`。只固定检索到的目录，重启后核对顺序。将目标移走并在同一位置创建另一个游戏，核对 `recent-blocked` 保留原会话，`recent-refreshed` 显示新 ID。另测确认期间换源、两窗口交错固定、搬迁后重新定位和历史文件加锁失败。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy_tests::projects::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-cli --test native_project_check new_project_controls
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-cli -p xgc-editor -p xgc-player
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_CREATE_OUTPUT = (New-Item -ItemType Directory -Path "tmp/projects-$([guid]::NewGuid())" -Force).FullName
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "$env:XGC_CREATE_OUTPUT-shots").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib project_folder_review_three_sizes -- --ignored
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib recent_sources_three_sizes -- --ignored
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib project_workflow_at_three_widths -- --ignored
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_projects.py $env:XGC_CREATE_OUTPUT "$env:XGC_CREATE_OUTPUT-check" --windows
$env:XGC_ORDER_OUTPUT = (New-Item -ItemType Directory -Path "$env:XGC_CREATE_OUTPUT-order").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib scene_drag_at_three_sizes -- --ignored
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_order.py $env:XGC_ORDER_OUTPUT "$env:XGC_ORDER_OUTPUT-check" --bin xgc/target/debug --windows
```

[复验脚本](scripts/verify_projects.py)检查每个工程的两个实体、场景登记、默认入口、按名称加载、两种运行方式各 60 帧的状态和原工程文件。入口应位于构建顺序的第二项。Windows 的 `--windows` 另需 Pillow、空闲图形桌面与 100% 缩放。它在副本中把第一项设为入口，退出后从另一个进程的最近列表重开，验证 Play 期间不能编辑、Stop 后保存只改变新入口。省略此参数仅执行文件和回放检查。详见[实测记录](../../../Docs/决策记录.md#验证与测量)。

[场景排序](../../crates/xgc-editor/src/app/hierarchy_tests/projects/order.rs)另建三份四场景工程。检查 `scene-list`、`scene-preview`、`scene-drop`、`scene-side`、`scene-max`、`scene-unindexed` 的拖动线、启动标记和数量。[回放脚本](scripts/verify_order.py)读包内清单，逐个按名对照启动与回放。Windows 的 `--windows` 会短暂置前测试窗口并操作鼠标，分别取消和保存一次换序，在副本上检查仅清单变化。省略该选项可以只做打包和选关对照。

## 从空目录制作收集关

先在仓库根目录设置 `XGC_SAVE_PROJECT` 为 XGame 绝对路径，`XGC_WINDOWS_OUTPUT` 为工程外空目录。运行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib template_first_frames_at_three_sizes -- --ignored --nocapture`。[模板回归](../../crates/xgc-editor/src/app/hierarchy_tests/projects/templates.rs)逐字节对照三种模板卡与新建工程的游戏相机，检查三档 `template-card`、`template-side`、`template-max` 和 `template-created`。用 `Ctrl+P` 长按、暂停后停止，还要检查在名称输入框中不会开始试玩。

先构建同一版本的 Windows 工具包。以下命令在仓库根目录执行，需要 wgpu 和两个尚不存在的输出目录。第一条测试使用编辑器面板创建三个独立工程，点选第一颗星并试玩。第二条使用[回放脚本](scripts/verify_collect.py)检查三份工程，导出第一份，校验独立程序和包内的脚本、六语文本、键位。

```powershell
$env:XGC_COLLECT_OUTPUT = (New-Item -ItemType Directory -Path 'tmp/collect-projects').FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib collect_level_at_three_widths -- --ignored --test-threads=1
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_collect.py $env:XGC_COLLECT_OUTPUT tmp/collect-play --bin dist/XGC
```

默认路线为上、右、下。原生工程和导出包都先完整跑一局，再换一份数据目录，收一颗后关进程，重开接着通关，再重开按 E 清零。对照四段逐帧轨迹、十张截图以及存档中点亮的数量。工程和游戏目录中的文件摘要和时间戳应保持不变。

用 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib collect_level` 另测改线、越界和另存。人工制作步骤见[制作第一关](../../docs/user-guide.md#用收集关制作第一关)。独立开发者制作与[干净目标机交接](../dawnline/README.md#目标机交接)须另行记录。

## 资源选择工作窗口

在仓库根目录设置 `XGC_SAVE_PROJECT` 为 XGame 绝对路径、`XGC_WINDOWS_OUTPUT` 为工程外已创建的空目录、`RUST_TEST_THREADS=1`。实窗脚本使用 Pillow 与 100% 缩放，目标目录须不存在。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored resource_window_ inspector_mixed_resource_
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_picker.py --bin xgc/target/debug --project "$env:XGC_SAVE_PROJECT" --out "$env:XGC_WINDOWS_OUTPUT/win32"
```

- 比较三档 `bottom`、`side`、`max`、`blocked`、`browse`、`draft`。试切换、隐藏找回、换选、取消、重新打开。脚本挂载顺序改变后刷新也不得写入。输入名称后检查关窗、切场和替换请求都能找回原稿。
- 只读 XGame 多选 #12 与 #13，搜索 `asset`，比较三档 `group-field`、`group-targets`、`group-left`。核对停靠后的原名单和命令文字。移回底部单选 Platform，检查 `group-blocked` 中清除与应用都失效。点 **Reselect** 找回原组，对照 `group-preview`、`group-result`、`group-undo` 的模型、地面和编号。
- 临时工程另测同数换选、倒序重选、文件替换、GUID 冲突、错误类型拖入、原列表变化与缺项。核对脚本单项替换、追加与删除，音频和内建模型取消后再应用。材质保留各自覆盖，重复应用不产生历史。保存后重新打开核对材质和挂载顺序。
- 实窗搜索 `asset`，在 `field` 中确认引用行。打开选择器后保持鼠标静止，检查页签出现。新增实体并保存，对照对象数与地面材质。另按下文四类资源实窗步骤复验取消、保存与体检。双击仍按[引用定位](#双击引用定位)复验。

## 文件依赖检查

沿用[资源目录与缩略图](#资源目录与缩略图)的环境及三档截图路径。运行下列测试，核对 `context`、`fox`、`buffer`、`narrow`、`owners`。右键 Fox.gltf，确认来自展示关 #25 的模型字段及 Fox.bin、Texture.png 两项外链。点缓冲反查模型，返回后停靠右侧，打开引用窗口。另测同名右键目标、Lua 缺项与修复、注释与动态路径、越界外链、移除后重扫、报告复制和窗口关闭找回。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored links_fox links_model links_script asset_browser_context_actions
```

## 模型和材质导入

沿用[资源目录与缩略图](#资源目录与缩略图)的三档环境和串行设置。在仓库根目录运行以下命令。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture asset_import_ docked_windows_leave_room preview_boundary_
```

只读 XGame 的 `all`、`reuse`、`changed`、`narrow` 依次复核 7 项构建、7 项复用、仅 Fox 改为 0 个剪辑、右侧停靠及清缓存。检查首行、Fox、末行纵坐标分离。临时工程的 `first`、`failed`、`recovered` 检查移走缓冲后仍看到原图和 3 个剪辑，恢复后复用。另用 Fox 和 Wood 副本改一个顶点，复核[构建次数](../../../Docs/决策记录.md#验证与测量)、纹理、蒙皮、动画、独立读取、输入变化拒写和同名保护。

## 资源引用分组与返回

沿用[资源选择工作窗口](#资源选择工作窗口)的环境变量，在仓库根目录运行。GPU 用例只读 XGame，其余用例使用临时工程。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored reference_group_ resident_panels_narrow_source
```

- [模型反查](../../crates/xgc-editor/src/app/hierarchy_tests/models/references.rs)对照三档 `groups-box`、`chain`、`scenes`、`inspector`、`return`、`prefabs`、`side` 和 `max`。查 Box，展开第一条实例来源，定位 Middle 再返回。检查查询和分组、撤销栈与原世界。临时变体复用基底并嵌套挂载，检查 #55 到 #16 的映射、覆盖值和来源缺失。
- [音频](../../crates/xgc-editor/src/app/hierarchy_tests/audio.rs)对照 `groups-audio`，切换字段与脚本筛选。缺失脚本、注释和动态路径不得混入已知绑定。参照[试听验收](#音频绑定与独立试听)复验实际包内文件。
- [脚本](../../crates/xgc-editor/src/app/hierarchy_tests/scripts.rs)对照 `groups-script`、重复挂载字形和跳转焦点。在离开提示显示期间移动目标槽位，分别点保存和放弃，检查两次均未切换或改写原场景。取消后返回列表，应能按新槽位继续。
- 实窗可在副本中将 character 场景 #4 的首个脚本临时改为展示场景 #35 的脚本。打开 CameraFollow 反查后从外部还原 character，点击旧结果应留在原关，返回后检查旧结果已消失。

## 从资源放置预制体

在仓库根目录设置 `XGC_SAVE_PROJECT` 为 XGame 绝对路径、`XGC_WINDOWS_OUTPUT` 为工程外已创建的空目录、`RUST_TEST_THREADS=1`。GPU 用例复制工程后再修改。实窗命令的输出目录必须尚未创建。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture hierarchy_tests::placement assets_expand_cache_refresh asset_browser_place_button
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --lib -- picking_respects
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_placement.py --bin xgc/target/debug --out "$env:XGC_WINDOWS_OUTPUT/win32"
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_placement.py --bin xgc/target/debug --out "$env:XGC_WINDOWS_OUTPUT/precise" --precise
```

- 比较三档 `start`、`drag`、`placed`、`card`、`hover` 和 `cancel`。检查预览底面、位置提示、实际成员与撤销、重做、保存重开，卡片切换不能挤动邻项或改变视口。
- 精确模式对照 `closed` 和 `open` 的视口、目标投影，再看 `entry`、`invalid`、`exact`、`exact-side`、`exact-bottom`、`exact-max` 和 `exact-reopen`。输入 NaN 后不能提交，改回数值并停靠、取消、找回，坐标应保留。实窗两条路径均在副本里先按 Esc，再重新打开、放置、保存、撤销和重做。
- 在拖动和点击两种模式按 Esc，另测视口外松手、右键、预览后修改预制体再点确认。拒绝时工程编号及世界不变，应能重新预览并提交。实窗再比对路径、时间和文件摘要，保存后执行项目体检。

## 资源目录与缩略图

在仓库根目录设置 `XGC_SAVE_PROJECT` 为 XGame 绝对路径，`XGC_WINDOWS_OUTPUT` 为工程外已创建的空目录，`RUST_TEST_THREADS=1`。此组实际走 GPU 和离屏截图。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture asset_browser_ english_browser_header content_search_combines drop_previews_until_confirmation dragging_from_filtered_browser
```

- 比较三档 `cards`、`list`、`paths` 和 `same`。分别点击 Components 和 Scripts 下的 Spinner.lua，确认完整选择路径。检查模型缩略图、材质基色、不同工程同名材质、损坏后刷新与右键目标。
- 对照 `tree`、`resources`、`bottom`、`side`。核对目录收藏、前进后退、最大化后恢复、窄栏筛选和结果计数。另测收藏重启和损坏保护、移除目录后刷新、筛选后未换选择时逐像素恢复滚动位置。比较只读工程摘要与修改时间。
- 在 XGame 副本增加 2,100 个文件，对照三档 `filtered`、`revealed`、`tiles`、`reference`。搜索末尾 Concrete.mat，清空后列表和网格都应保留该材质并显示 Ground 引用。另用临时工程整体移动材质与元数据，刷新后用原 GUID 核对新路径，旧位置和选择必须失效。
- 更换后按下文的[材质](#材质绑定与引用定位)、[模型](#模型绑定与几何复验)、[脚本](#脚本挂载与切场)及音频用例复验反查、取消、应用、撤销和保存。每个 `XGC_*_OUTPUT` 均使用独立已存在的空目录。

## 材质受光对照

在仓库根目录设置 `XGC_SAVE_PROJECT` 为 XGame 绝对路径，`XGC_WINDOWS_OUTPUT` 为工程外已创建的空目录，`RUST_TEST_THREADS=1`。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture lit_material_
```

查三档 `concrete`、`blue`、`metal`、`side` 与 `max` 的独立材质球和目标网格。用单独的渲染器按 GUID 拍摄参照，核对两张纹理、关闭粗糙度覆盖后的变化和同路径文件改写。检查 `missing.png`、损坏后拒绝应用、刷新修复和取消。实窗换绑见下节。

另选一个空的 `XGC_WINDOWS_OUTPUT` 目录，将上方测试过滤词换成 `lit_scene_`。核对三档 `compare`、`stale`、`redlight`、`side` 和 `full`。切换灯光后旧快照须提示重拍，恢复原灯光后再比较。两张图分别与原场景、实际应用后的独立渲染逐像素比较，撤销后核对整个世界数据。故意改坏文件只在临时工程操作，重新截取和应用都要拒绝，修复后刷新须能恢复。

## 材质绑定与引用定位

在仓库根目录执行。[交互回归](../../crates/xgc-editor/src/app/hierarchy_tests/materials.rs)使用真实的 Ground 数据和临时工程，检查拖放、错误类型、重复 GUID、无元数据路径、失效引用、提交前的文件变化、Play、历史、跨场景与预制体反查。未选对象时从资源面板查找异常，预览与取消后逐文件比较路径、内容和修改时间。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy_tests::materials::
```

下列复验需要 GPU 和[已准备的示例工程](../../../README.md#编辑项目源码)。三档各另存一份工程，保留应用前、预览、应用后与重开的截图。检查 Inspector 第一行能直接选择材质、搜索时视口宽度稳定、预览显示实体覆盖，应用后仍选中 Ground 且地面呈蓝色。撤销应恢复 Concrete，重做、保存并重开后，BlueGloss 应列出 Ground 和 Spinner 两处引用。

```powershell
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_MATERIAL_OUTPUT = (New-Item -ItemType Directory -Path "tmp/materials-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib xgame_picker_at_three_widths -- --ignored
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor -p xgc-cli
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_resources.py "$env:XGC_MATERIAL_OUTPUT-windows"
```

最后一行是独立的 [Windows 实窗复验](scripts/verify_resources.py)，需要 Pillow 和 100% 缩放。只向脚本启动的两个编辑器窗口投递消息。先换为 BlueGloss，再从新进程换回 Concrete，两次都验证取消、保存前文件不变、保存后实体的其他字段不变、正常关闭和体检。结果见输出目录的 `results.json` 和[实测记录](../../../Docs/决策记录.md#验证与测量)。

## 材质参数覆盖

在仓库根目录使用已准备的 XGame。[交互用例](../../crates/xgc-editor/src/app/hierarchy_tests/materials.rs)在临时工程检查字段搜索、字段路径、只读、覆盖位互不影响、坏文件回退及撤销重做。GPU 用例只读打开工程，所有切换都在内存完成。截图输出到系统临时目录的 `xgc-material-override`。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_COMPONENT_PROJECT = (Resolve-Path projects/XGame).Path
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy_tests::materials::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib material_override_at_three_widths -- --ignored
```

三档都在 Ground 上换用 BlueGloss，按 `roughness_override` 搜索并点击覆盖。检查实体保存值不变，材质值与预览相同。观察八帧确认控件不移动。清除引用时核对模型值，逐步撤销回到原始状态。各档再按[只读截图步骤](../../docs/user-guide.md#编辑器xgc-editor)检查默认布局。

## 检查状态图

在 `xgc` 目录给 `XGC_WINDOWS_OUTPUT` 指定新目录。运行 `cargo test -p xgc-editor --lib -- --include-ignored --nocapture animator_graph_`。临时工程使用展示场景 Fox、模型和原 Lua。按[检查动画状态图](../../docs/user-guide.md#检查动画状态图)复核三档。拖节点只移动目标，平移同步移动，缩放再复位必须回到原位置。点击第 1 条边检查 speed 阈值，暂停到第 151 步对照基础层与 upper 的独立参数、权重、淡入与遮罩。核对停靠、切换和截图期间状态哈希不变，停止还原、关闭重开可用且不改变场景。

## 相机逐灯对照

在 `xgc` 目录设置 `XGC_WINDOWS_OUTPUT` 为独立可写截图目录，运行 `cargo test --locked -p xgc-editor --lib -- --include-ignored --nocapture --test-threads=1 light_check_ camera_preview_matches_ inherited_roughness_`。

1. 在 1280、1440、1920 三档从 Scene 的 View 打开 Lighting，点 Check Camera。测试场景第十盏超限，移除它的差异为零。逐盏切回前九盏，每盏都应改变实际画面。记录本机第九盏改变 10,082 / 147,456 像素，跨设备只要求有差异。
2. 从画面 80% 处反拖到 20% 处。三档都选中 53,592 像素，仍包含全部差异。切换 Highlight Changes、换到第十盏，选区大小不变，差异回到零。重置选区，右停靠、最大化、返回，检查世界数据和撤销栈无变化。
3. 选未启用且近裁剪面为负的相机应给出错误，修复后 Capture Again 可恢复，主相机不变。仅关灯时相机预览应更新，恢复灯光后逐字节复原。另验四种宽高比的游戏相机边缘与参数继承、覆盖和撤销。

## 灯光槽位与场景冲突

从 `xgc` 执行，先将 `XGC_WINDOWS_OUTPUT` 设为独立的可写截图目录。

```powershell
cargo test --locked -p xgc-render --lib -- light_slots_
cargo test --locked -p xgc-editor --lib -- --include-ignored --test-threads=1 --nocapture light_slots_ scene_changes_
```

临时场景放一盏方向光和九盏点光。对照三档 `menu`、`overflow`、`priority`、`side`、`edit`。逐盏关闭并排除候补灯的影响，读取 Scene 原生纹理。前九盏各自须影响画面，第十盏在移到首位前不能改变画面。对照[槽位实测](../../../Docs/决策记录.md#验证与测量)。调整优先级再撤销须恢复原图，重做并保存重开须保留顺序。另测新增后取消保留原选择、移除须应用、隐藏后找回、撤销导致草稿过期、Play 只读、本地与磁盘仅灯光不同也能识别冲突并返回灯光页。

## 角色实跑联调

在 `xgc` 下设好同版的 `XGC_PLAYER` 和旁边的 `xgc`，指定 `XGC_WINDOWS_OUTPUT`。串行运行 `cargo test -p xgc-editor --lib -- --include-ignored --nocapture motion_trace_` 和 `cargo test -p xgc-sim --test character_ground --test character_kcc`。测试将 Fox、角色控制器、坡面和[速度驱动脚本](locomotion.lua)放入临时工程，保留附加层。按[角色运动回看](../../docs/user-guide.md#回看角色运动)核对三档图。

第 3 步按 D，38 按 F 加速，69 按空格，70 松开。暂停回看 69 仍在坡上，70 离地，92 核对空中层权重。落地后 142 松开移动和加速，155 按 R 回到起点，156 松开。基础层在 1、4、39、143、144 步依次为 Idle、Walk、Run、Walk、Idle。解除加速后按配置每步只跳一条边。Footfall 在第 39 步发出、第 40 步脚本处理。无回调时不能出现成功记录。核对 170 步编辑器、工程播放器、两次整包回放的世界哈希，另对照三次播放器完整记录。

## 编辑状态图

沿用[状态图检查](#检查状态图)环境，执行 `cargo test -p xgc-editor --lib -- --include-ignored --nocapture graph_edit_`。按[编辑动画状态图](../../docs/user-guide.md#编辑动画状态图)操作临时 Fox。基础层第一条边从大于等于 0.5 改成小于 0.5，撤销、重做、保存并重开，第一步应转入 Walk。另测只改附加层，第一步基础层仍为 Idle，附加层进入 Survey 且遮罩保留。三档检查底部条件区、右侧节点和跨节点的连线。核对错误端点、重复名字、损坏模型、改选、外部改值和未确认输入均不能误提交。无基础组件时从空图创建，确认一次撤销还原。

## 多选动画图字段

沿用[状态图检查](#检查状态图)环境，运行 `cargo test -p xgc-editor --lib -- --include-ignored --nocapture graph_field_ prefab_graph_`。按[多选操作](../../docs/user-guide.md#同时调整多个对象的动画图)复核。

- 用独立 Fox 副本，倒排第二个对象的状态和转场，插入额外层。三档对照 `graph-field-mixed`、`graph-field-applied`。采用 #26 的阈值后暂停单步，分别检查基础层与 upper 的实际状态。停止、撤销、重做、保存重开再单步。
- 对照 `graph-field-guard`、`graph-field-draft`。隐藏新增状态的草稿，确认同一组件的时钟和嵌套字段不可批改，返回草稿后仍能应用或取消。确认附加层草稿不挡基础层参数。
- 对照 `graph-field-blocked`、`graph-field-review`。给 #26 增加同源同目标同条件转场，检查定位和取消不写入。另测缺少参数、层名或状态名重复、特殊字符映射键、按键微调、超范围权重拒绝与重置。向 speed 输入 `1e45` 后检查原值及历史不变，再输入 `0.25`，确认整组更新且一次撤销复原。
- 在原比例和缩小后的画布上点击平行转场、自循环的 #4，改变条件并应用。另测在 #4 松手，同一帧移出窗口或移到 #5。只有第 4 条改变，撤销恢复。三档对照 `graph-field-fifth`，反向点 #5 修改并应用，检查 #4 完整保留。
- [预制体动画图](../../crates/xgc-editor/src/app/hierarchy_tests/models/graph_fields/prefab.rs)对照三档 `source-options`、`source-review`、`source-blocked`、`source-restored`。让两份 Fox 的状态、转场及层与来源顺序不同。确认前给第二个来源加重复转场，检查整组拒绝。修复刷新后只恢复 upper 层门槛，检查单步状态、撤销、重做与重开。
- 在[按实例还原共有字段](#按实例还原共有字段)运行 `--graph`。框选三个成员，依次点 **Speed**、**Compare Prefabs**、**Revert Field**，保存后核对完整动画图。另测[同起止条件不同的转场、转义键、越界权重和来源重排](../../crates/xgc-editor/src/app/hierarchy_tests/mixed/prefab_graph.rs)。

## 录制变换剪辑

在 `xgc` 目录给 `XGC_WINDOWS_OUTPUT` 指定新目录，把 `XGC_PLAYER` 指向和 `xgc` 同目录的本批播放器。运行 `cargo test -p xgc-editor --lib -- --include-ignored --nocapture transform_clip_ transform_field_ clip_conflict_`。按[录制局部变换](../../docs/user-guide.md#录制局部变换)复核三档的记录、侧栏分组、数值编辑、绑定和运行图。验证冲突草稿、文件同名不覆盖、缺失和损坏后恢复、关键帧与场景分别撤销、保存重开后半秒位置和停止还原。单次播放 90 步检查末帧驻留。循环播放分别在第 1、30、60、90 步比较编辑器、源码工程和整包的状态哈希。

对照 `clip-field`、`clip-invalid`、`clip-preview`、`clip-key`、`clip-bound` 与 `clip-play`，坏文件不能应用，浏览曲线不修改场景。选用 Lift 后保存重开，第 30 步局部高度应为 2 米，停止还原。另测直接输入无效、候选被替换、解除引用、同组选中状态机对象时整组拒绝和录制后直接双击定位。

对照三档 `conflict-locked`、`conflict-clear`、`conflict-play` 和 `conflict-restore`。选用局部剪辑后试写模型动作、根运动、添加状态机或删除 Transform。确认整组未写入，选择、保存点与重做仍在。解除绑定、撤销、单步、停止后再次检查引用和原文件。另用已有冲突的场景验证解除、保存、重开与播放。

## 状态机时钟与根运动

在 `xgc` 目录给 `XGC_WINDOWS_OUTPUT` 指定空目录。运行 `cargo test -p xgc-editor -p xgc-sim --lib --test root_motion -- --include-ignored --nocapture animator_clock`。临时工程只取展示场景 Fox、原模型及其 Lua，用 560 步逐帧核对时长和事件。首次进入 Survey、Walk、Run 分别在第 1、151、300 步，首帧事件均只发一次。三档检查暂停时游戏实际剪辑和 Walk 第 0 帧独立，截图前后状态哈希相同，停止恢复原场景。另用 1 秒轨道从 0.75 秒推进两个半秒，验证循环和非循环位移以及整圈零秒事件。

## 动画剪辑绑定和事件

在 `xgc` 目录把 `XGC_SAVE_PROJECT` 指向只读 XGame，给 `XGC_WINDOWS_OUTPUT` 指定新目录。用 `cargo test -p xgc-editor --lib -- --include-ignored --nocapture animation_event_` 在只读工程和临时副本中验证[绑定剪辑和编辑事件](../../docs/user-guide.md#绑定剪辑和编辑事件)。三档分别检查底部录入、提交、右侧冲突、恢复原表和重新关联。在 XGame 的 Fox 上检查状态机接管后不可绑定，内存修改不保存到原文件。验证缓冲损坏后绑定不入撤销栈，修复后重载可重试，重复绑定不产生多余撤销。验证中文名称、隐藏和换选找回、删除撤销和重新打开。将 Walk 第 1 帧设为 Footfall 并保存重开。Play 暂停后第 1 步事件入队，位置仍为零，第 2 步队列清空且脚本把 X 改成 19，Stop 恢复编辑世界。

## 独立动画窗口

在 `xgc` 目录把 `XGC_SAVE_PROJECT` 指向只读 XGame，`XGC_WINDOWS_OUTPUT` 指向新目录。运行 `cargo test -p xgc-editor --lib -- --include-ignored --nocapture animation_sheet preview_boundary_`。按[检查模型动画](../../docs/user-guide.md#检查模型动画)核对三档截图。检查 Window 底部布局命令可见、Run 初始与拖动姿态不同、Curves 放大和右停靠的播放头对齐、无命中筛选和关闭后重开。核对世界数据和撤销栈不变。另用临时副本验证缓冲损坏后不显示旧轨道、修复后能重新加载。游戏暂停时调整分隔线仍只能停在第 1 步。

## 模型比例与剪辑

在仓库根目录设置 `RUST_TEST_THREADS=1`，`XGC_SAVE_PROJECT` 指向已准备的 XGame，`XGC_WINDOWS_OUTPUT` 指向工程外已创建的空目录。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --lib model_clip_positions
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored model_clips_
```

比较三档 `fox`、`walk`、`survey`、`run` 的 Fox 尺寸与标尺，确认取消后世界和历史未变。用临时工程对照 `rest`、`start`、`scrub` 和右侧的 `side`，核对隐藏暂停、换模后拾取包围盒与撤销。真实换模和重新打开见下节。

## 模型绑定与几何复验

在仓库根目录执行。[交互回归](../../crates/xgc-editor/src/app/hierarchy_tests/models.rs)用临时工程检查搜索目录优先级、拖放与撤销、重开、错误类型、重复 GUID、异常定位及预览后外链丢失。[预览单测](../../crates/xgc-editor/src/app/resource_picker/geometry.rs)检查无索引网格、旋转、贴图与遮挡。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy_tests::models::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib resource_picker::geometry::
```

下列复验需要 GPU 和[已准备的示例工程](../../../README.md#编辑项目源码)。最后一步沿用[材质复验](#材质绑定与引用定位)的 Windows 环境，在独立副本中启动两次编辑器，检查更换模型、恢复球体及两次保存后的体检结果。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_MODEL_OUTPUT = (New-Item -ItemType Directory -Path "tmp/models-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib xgame_model_picker_at_three_widths -- --ignored
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor -p xgc-cli
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_resources.py "$env:XGC_MODEL_OUTPUT-windows" --models
```

三档各另存一份工程。依次检查 `sphere`、`fox`、`box`、`bound`、`focused`、`references`、`restored` 截图。预览 Fox 时 Bouncer 仍为球体。应用 Box 后，同一条射线在球体外、盒角内。重开后点击该位置应选中 Bouncer，按 F 后包围盒八角全部在视口内。恢复球体后原射线应落空。GPU 用例最后一次恢复只改草稿，磁盘保留 Box 供体检、打包与回放。见[实测记录](../../../Docs/决策记录.md#验证与测量)。

**从空白场景复验。** 在[双场景工程](#从空目录到两个场景)的副本里，将 XGame 的 `Fox.gltf`、`Fox.bin` 和 `Texture.png` 复制到 `Resources`，不复制元数据。选中跳台关实体，设 Y 为 −0.5、三轴缩放为 0.02，添加 `render.mesh` 并选择 Fox。检查缺少世界变换时的提示。点 **添加世界变换**，撤销、重做、保存并重开。确认模型可见、世界位置与缩放正确，引用为 `Resources/Fox.gltf`，没有生成元数据。体检并打包，核对两个外链已随包导出，工程与包各运行 60 帧比较状态。

## 横竖屏回放

用同版独立播放器设置 `XGC_PLAYER`，指定新目录 `XGC_WINDOWS_OUTPUT`，在有 GPU 的机器执行 `cargo test -p xgc-editor --lib hud_replay_languages_and_pointer_match_player -- --ignored --nocapture`。回归复用上次菜单制作步骤，在临时工程装入六种译文和响应脚本。游戏语言只用于验收这份样例。

- 在 1280×720 和 720×1280 两种游戏画幅运行无头播放器。每种译文在继续按钮按下、移到外面松开，确认取消。分别点击提示和继续，检查游戏脚本输出及语言。
- 在 1280×720、1440×900 和 1920×1080 三档编辑器中切换 `Game text`、画幅和 `Test Input`。36 次底图与相应播放器的首帧像素差均为零，36 次点按均命中继续按钮，试按后世界和脏标记保持原值。
- 用 [回放记录](../m2-course/README.md#回放画幅与指针)分别启动原生窗口和无头播放器。比较同一步的游戏窗口大小、输入轨迹及译文，避免只验证一条入口。 Windows 上用 Dawnline 指定日语和 640×720，第二步在中心按下、第三步原地松开。两次回放第 1、3、5 步的 PNG 与五步轨迹文件逐字节相同。

## 游戏内暂停与恢复

先构建同版 `xgc-player`，把 `XGC_PLAYER` 指向该程序，`XGC_WINDOWS_OUTPUT` 指向截图目录。GPU 串行执行。用临时工程从层级树建立面板、标题和两个按钮，通过属性栏创建、挂载并保存 Lua。重开后让 Game 与独立播放器分别输入 P、Tab、Enter、Tab、Enter。核对三档 `step1` 到 `step7`、焦点与提示文字、逐步世界哈希和整张游戏纹理，停止后复核作者场景。另用连续八个暂停步查速度、粒子、音频和单次确认。

在 `xgc` 目录运行 `cargo test --locked -p xgc-host --test game_pause`。默认暂停时原声部不推进。启用过渡的测试中，48 kHz 环境音在两步内从约 0.20 降至 0.05，第四步菜单声使首样本达到约 0.1125，第六、七步回到原音量。检查中途反转、重复请求、切场清空和错误后重试。三档 GPU 测试还需逐步核对独立游戏的 `pcm_hash`。第四、六步各有一个 UI 声部，第七步场景增益回到 1。同一时刻重画不增加步数。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-host --test game_pause
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored hud_menu_
```

## 新建 Lua 脚本

设置 `XGC_WINDOWS_OUTPUT` 为截图目录，串行运行。检查三档 `list`、`check`、`right`、`max` 和 `apply`。脚本只写到临时工程，先检查再创建，核对原文和实际挂载。另查语法错误、外部占名、残留元数据、越界、清单变化及切场、关闭和取消丢弃时的草稿保护。验证挂载可撤销、重做并保存重开。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored lua_create_
```

## 展开脚本源码

在仓库根目录设置 `RUST_TEST_THREADS=1`，`XGC_SAVE_PROJECT` 指向只读 XGame，`XGC_WINDOWS_OUTPUT` 指向工程外已创建的空目录。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored script_reader_
```

对照三档 `source-preview`、`source-reader`、`source-find`、`source-side`、`source-max`。在 Main Camera 查找 `TARGET_NAME`，确认换到右侧时保留第二处命中，最大化再返回后无编辑。临时工程验证长行末尾、重复跳转、复制、顶层报错不执行、磁盘变更拦截和刷新后仅替换中间槽。实窗保存复验见下节。

## 脚本挂载与切场

在仓库根目录执行。[交互回归](../../crates/xgc-editor/src/app/hierarchy_tests/scripts.rs)检查中间项替换、追加、删除、顺序与单步派发、错误类型、重复 GUID、短路径、同一文件多次挂载、草稿和预制体反查。跨场景用例定位到第 25 项。只读预览用例检查顶层会报错的脚本、末尾语法错误、应用前的外部修改和取消后的文件快照。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy_tests::scripts::
```

三档交互需要 GPU 和[已准备的示例工程](../../../README.md#编辑项目源码)。每档在副本中为 Spinner 追加两个临时脚本，选中中间项，检查错误行高亮和禁用的应用按钮，再换成 Jumper。检查撤销、重做、保存重开和按下标定位 Bouncer。输出目录内的截图分别记录列表、语法错误、同名脚本、源码预览、替换、反查和资源面板。

```powershell
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_SCRIPT_OUTPUT = (New-Item -ItemType Directory -Path "tmp/scripts-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib xgame_script_picker_at_three_widths -- --ignored
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor -p xgc-cli -p xgc-player
```

以下两组独立实窗测试要求 Windows、Pillow 和 100% 缩放。第一组用上述 XGame 副本，第二组用[从空目录创建的双场景工程](#从空目录到两个场景)，需先按该节生成 `XGC_CREATE_OUTPUT`。每次使用新的输出目录，原工程保持只读。

```powershell
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_resources.py "$env:XGC_SCRIPT_OUTPUT-windows" --scripts "$env:XGC_SCRIPT_OUTPUT/脚本 试作 1280"
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_script_scene.py "$env:XGC_CREATE_OUTPUT/跳台 试作 1280" "$env:XGC_SCRIPT_OUTPUT-flow"
```

[引用复验](scripts/verify_resources.py)从资源浏览器定位 Spinner 的第二个挂载项。两次启动分别切到 A_Mid 和 Jumper，逐次核对其他字段、保存和体检。[无插件切场复验](scripts/verify_script_scene.py)只在副本中创建 `Scripts/Finish.lua`，通过窗口为实体添加脚本组件并挂载。比较挂载前两个入口的状态，再检查挂载后工程与包从默认入口、跳台关和通关场景各运行 60 帧的结果。自动切场只验证脚本链路，首款游戏仍需玩家实际完成关卡。结果见各输出目录的 `results.json` 和[实测记录](../../../Docs/决策记录.md#验证与测量)。

## Play 诊断与热重载

在仓库根目录运行。先用[工作区回归](../../crates/xgc-editor/src/app/hierarchy_tests/play_diagnostics.rs)验证首次挂载、运行时错误、切场、热重载、资源缺失和原生插件拒载。[多挂载回归](../../crates/xgc-script/tests/mounts.rs)检查第二个文件失败时，第一个候选也不能报告成功。

用[恢复回归](../../crates/xgc-editor/src/app/hierarchy_tests/play_diagnostics/recovery.rs)同时触发两个来源。三档截图中，`partial` 在第二步显示一个已恢复的回调和一个持续失败的挂载，底栏只报 1。点 Clear 后的 `pending` 保留第 37 行和来源。修好后 `resolved` 显示第三步恢复，底栏错误数消失。另查热重载候选失败时清空历史，原版本仍有提示。批模块恢复不应归功于单个成员，成功执行 update 也不能解除 start 的故障。

[日志交互](../../crates/xgc-editor/src/app/hierarchy_tests/console.rs)连续触发三次同一错误再修复。对照三档 `both`、`filtered`、`record` 和 `returned`，核对折叠行计数 3、信息 1、筛选与可选文字。原回调要实际执行成功才能解除底栏告警。另查滚动列表中双击路径、窄栏双击实体、详情返回和不同目标间连续点击。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy_tests::play_diagnostics::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-script --test mounts
```

GPU 测试需要[已准备的示例工程](../../../README.md#编辑项目源码)。不传插件授权。观察三档 `plugin`、`trust`、`imports`、`steps`、`back` 的拒载原因、文件路径、直接导入、来源核实步骤及返回位置，以及临时脚本工程的 `error`、`line`、`fixed`、`stopped`。另用只读截图检查初始布局。实窗需要 Windows、Pillow 和 100% 缩放。

```powershell
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_PLAY_OUTPUT = (New-Item -ItemType Directory -Path "tmp/play-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib play_log_and_source_at_three_widths -- --ignored
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib recovery_at_three_widths -- --ignored
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored hierarchy_tests::console::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored source_jump relative_script_uses
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor
foreach ($w in 1280,1440,1920) {
    & xgc/target/debug/xgc-editor.exe $env:XGC_SAVE_PROJECT --ui-shot "$env:XGC_PLAY_OUTPUT/source-$w.png" --ui-size "${w}x720"
}
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_play_log.py "$env:XGC_PLAY_OUTPUT/windows"
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_plugin_review.py --out "$env:XGC_PLAY_OUTPUT/plugin-window"
```

在三档 `error` 核对单步后仍显示第 1 步、#1、`paths[0]` 和两个版本。检查 `line` 的第 37 行及 `fixed` 的旧错误和成功记录，恢复后置顶提示应消失。重复挂载、空槽移动、文件删除以及在磁盘改写后派发旧回调由上述两组测试复核。

[源码对照](../../crates/xgc-editor/src/app/hierarchy_tests/source_jump.rs)复核三档 `different`、`missing`、`same`、`tools`。核对原行、现行、文件移走和恢复、个人工具入口。Windows 额外用 rustc 在临时目录生成带空格与中文名的参数记录程序。先改文件，首次点击必须被拦截。刷新后再点击才会启动，检查收到的位置和磁盘原文。

[插件实窗](scripts/verify_plugin_review.py)在 XGame 副本抽查打开、拒载、详情、导入名、复核和返回时的编辑器模块，关窗后复核文件与时间。单元测试另用临时文件造成摘要失配，复核前后复制报告，恢复原件再核对。搜索库路径后返回须保留查询。

[实窗脚本](scripts/verify_play_log.py)在展示场景的独立副本中保留地面、Spinner 和相机，临时新建第四个实体。暂停后从外部保存错误脚本，再单步。核对旧错误、实体 #16 和第 37 行。修复后的更新函数先检查旧状态，再移动方块。检查新旧记录同时可见，停止后第四个实体仍在，撤销后恢复三个实体。核对正常退出、两份场景原文与 `results.json`。操作说明见[查看 Play 诊断](../../docs/user-guide.md#查看-play-诊断)。

## Windows 关窗确认

完成上面的 Debug 构建后，在 100% 缩放的 Windows 桌面从仓库根目录运行。指定一个尚不存在的输出目录。

```powershell
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_close.py tmp/close-recheck
```

[关窗脚本](scripts/verify_close.py)只向本次启动的编辑器窗口投递 Win32 消息，客户区固定为 1280×720。两份独立场景都先保存 3 个实体，再新建一个实体、请求关闭、取消并继续新建。第二次请求关闭后，保存组应有 5 个实体，放弃组应与 3 个实体的基准文件逐字节一致。两组均应正常退出。输出目录保留场景和 `results.json`。其他分支见[保存与离开场景](../../docs/modules/编辑器.md#保存与离开场景)。

## 距离衰减试听

在 `xgc` 目录执行 `cargo test --locked -p xgc-audio --lib`，再设置 `XGC_WINDOWS_OUTPUT` 并运行 `cargo test --locked -p xgc-editor --lib -- --include-ignored --test-threads=1 distance_preview_`。设备用例需要默认输出设备。

1. 临时工程中源音量 0.35，监听者在原点。距离 1 时输出增益 0.175，移到源点为 0.35。三档实际拖到 3 后约为 0.0875，复位后恢复。右停靠、最大化和返回均不能改动场景。脚本改变监听位置后核对本步实际距离与整块样本。关闭空间化后直送主输出，应不随距离改变。
2. 用损坏 WAV 验证报错，写回低电平脉冲后重试，播放中改变距离、隐藏、换选、进入 Play，检查独立声部退出。回调测试在四个不同距离连续读取同一段音频，校验采样位置不复位。不作扬声器听感判定。

## 播放总线监听

在 `xgc` 目录设置独立的 `XGC_WINDOWS_OUTPUT`，运行 `cargo test --locked -p xgc-sim --test audio` 和 `cargo test --locked -p xgc-editor --lib -- --include-ignored --test-threads=1 --nocapture bus_monitor_`。

1. 从 Spinner 属性栏和 Window 打开 Audio Mixer，编辑态只有路由与参数。Play 单步后检查实际 SFX 声源和脚本 BGM，总线与主输出共享步号。三档截图的 Peak 列须对齐，检查右停靠、最大化、复位与关闭。
2. 同时运行一份无监听的参考场景。每步比较世界哈希和 800 个游戏样本，检查九步监听。测试脉冲首样本约 0.170，独听音效约 0.070，静音音效约 0.100，隐藏、关闭和返回 Scene 后恢复。空场景第一块之前不得沿用上场读数，第一块全零显示 Silent。该回归比较设备提交前的 PCM，不评估扬声器听感。

## 音频区间试听

[区间用例](../../crates/xgc-editor/src/app/hierarchy_tests/audio/range.rs)在临时工程输入 25.125 和 75.250 秒，保存后重开仍绑定完整的 100 秒 WAV，其他声源字段与文件原文不变。设备用例只取低电平脉冲中间的半秒静音，原速一次应停在右端，开启循环后等 720 ms 仍在区间内，隐藏工具后停止。需默认输出设备、GPU 和已准备的 XGame。在仓库根目录运行。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/range-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-audio --lib audio_range_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored audio_range_ audition_
```

检查 1280、1440、1920 档的 `range-full`、`range-selected`、`range-side`、`range-max`。从四分之一拖到四分之三后，切换停靠位置应保留选段。复位、取消、换候选和刷新均不产生历史。双声道用例逐样本核对区间外的反向脉冲不会进入末帧、重采样或循环接缝。

## 音频绑定与独立试听

在仓库根目录执行。[编辑器用例](../../crates/xgc-editor/src/app/hierarchy_tests/audio.rs)检查声源参数、短路径与 GUID、丢失剪辑修复、错误类型与损坏 WAV、选中后文件改变、撤销重做和重开。反查用例分别检查当前草稿、另一场景、预制体和挂载脚本。下列回归不需要输出设备。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy_tests::audio::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-sim --test audio
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-audio --lib
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-cli --test cooked_publish packed_scene_and_lua_audio
```

[总线用例](../../crates/xgc-sim/tests/audio.rs)将主音量设为 0.5、音效静音。单位脉冲直接送主输出时，增益读数和输出样本都应为 0.5，默认音效应为 0。

[整包混音用例](../../crates/xgc-cli/tests/cooked_publish.rs)先运行源世界，打包后移走源码目录，再用宿主从包运行。逐样本对照首步的场景声源、第二步的脚本一次性声音和第三步的静音。检查未引用的第三段 WAV 没有入包。游戏状态哈希不能验证声音。

**参数与运行增益。** [输出回调](../../crates/xgc-audio/src/lib.rs)逐样本核对半速插值、零音量、双速循环和源帧回绕。属性栏用键盘检查音量与速率下界，点值列右端切换循环并撤销。Play 暂停时先检查“等待首帧”，单步后将分贝读数和世界中的增益对照。脚本切场也要等新场景完成自己的第一步。停止后显示“未运行”，历史不变。

**设备与 GPU 分开复验。** 第一条命令需要本机默认输出设备。用低电平脉冲检查原音自然结束、循环超过一秒、两种试听互切，以及换选、筛掉音源、刷新、查找异常和取消后停止。第二组需要 GPU 和[已准备的示例工程](../../../README.md#编辑项目源码)。每次使用新的输出目录。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib audition_ -- --ignored
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_AUDIO_OUTPUT = (New-Item -ItemType Directory -Path "tmp/audio-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib xgame_audio_picker_at_three_widths -- --ignored
```

分别检查 1280、1440、1920 档的 `source`、`shared`、`preview`、`replaced`、`browser`、`lua`、`locate` 截图。Spinner 的 0.35 应显示为 -9.1 dB。选择器在有无 GUID 的文件间切换时两种试听按钮位置一致，资源浏览器只提供原音。替换前 Beep 同时列出 Spinner 和 Jumper。替换后只列出 Jumper，Click 的声源行应能定位到 Spinner。对三份副本体检并打包，核对两段引用音频原文和未使用的 Unused 被剔除，再比较工程与包各运行 60 帧的状态。

在 100% 缩放的 Windows 上安装 Pillow 后运行[实窗复验](scripts/verify_resources.py)。两次启动分别从资源浏览器定位 Click 和 Beep。取消、应用、撤销和重做前后核对工程快照，保存后核对实体全部组件并运行体检。

```powershell
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor -p xgc-cli -p xgc-player
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_resources.py "$env:XGC_AUDIO_OUTPUT-windows" --audio "$env:XGC_AUDIO_OUTPUT/音频 试作 1280"
```

[新增声源复验](scripts/verify_audio_scene.py)需要先按[双场景验收](#从空目录到两个场景)准备 `XGC_CREATE_OUTPUT`。对三档产出的工程分别使用独立副本，实窗均为 1280×720。只复制无元数据的 Click.wav，在跳台关给实体添加声源、绑定并开启自动播放。核对关窗后剪辑和其他组件，确认没有补写元数据，并对照工程与包的默认入口、显式入口和通关场景。

```powershell
foreach ($w in 1280,1440,1920) {
    python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_audio_scene.py "$env:XGC_CREATE_OUTPUT/跳台 试作 $w" "$env:XGC_AUDIO_OUTPUT/音频 试作 $w" "$env:XGC_AUDIO_OUTPUT-flow-$w"
    if ($LASTEXITCODE) { throw "新增声源复验失败，工程宽度 $w" }
}
```
