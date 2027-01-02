# M3 鼠标手势与三档窗口验收

> **UI02 验收范围**　本分支已撤下旧图形入口。下文的窗口路径、坐标、截图和 `app::` 用例用于核对原操作及待恢复断言，未标明新入口的部分仍待恢复。无头测试须检查实际匹配数。以[编辑器台账](../../../ROADMAP.md#编辑器-ui-框架重构)为准。

[验收脚本](scripts/verify.py)使用原生 [LanternHarbor](../real-project/README.md) 项目。先让同一批构建的 CLI 在独立副本上读取并保存港口场景，以保存后的字节为对照。每次操作从另一份副本开始，首次保存必须与 CLI 一致。

| 项目 | 通过条件 |
|---|---|
| 窗口 | 缩放 100%，客户区高度 720，宽度分别为 1280、1440、1920。每档各做平移、旋转、缩放三项。 |
| 拖动 | 选中实体 5 `DockPostB`，沿红色 X 轴移到 `[-3, 0.55, 3.3]`，或沿红环正转 90°，或向外拖红色方块至 1.5 倍，缩放为 `[0.27, 1.1, 0.18]`。 |
| 保存 | 实体与世界的修订号各增加一次。仅预期的局部变换与对应的世界变换可以随之变化。数值容差为 10⁻⁵。 |
| 撤销与重做 | 一次撤销并保存后逐字节恢复对照，一次重做并保存后逐字节恢复拖动结果。关闭后文件不变，体检零问题。 |

## 变换手势事务

在仓库根目录运行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- gizmo::tests:: transform_ops::drag::tests::`。[事务测试](../../crates/xgc-editor/src/transform_ops/drag/tests.rs)直接验证预览、提交、取消、吸附、绕分支中心旋转、撤销和保存重开。复现误写时先将三轴缩放设为 4 并开始平移，撤销后另改为 3。即使对象 ID 和修订号都相同，过期拖动也不能把缩放写回 4。当前视口、相机预览和辅助绘制必须同时放弃旧预览。

[手柄几何测试](../../crates/xgc-editor/src/gizmo/tests.rs)从实际绘制的轴、圆环和中心点取样，验证非方形视口偏移、轴端命中、侧看切线和跨半圈的旋转方向。无效投影不能产生手柄。复验松手后悬停时，将各轴初始缩放设为 2，关闭吸附，从中心向右拖 16 像素，在偏移 40 像素处松开，同帧再移到起点左侧 20 像素。结果应为 3，撤销一次恢复 2。旧窗口误用最后的悬停位置，实测为 1.5。新视口需按实际手柄位置额外复验，不能只检查事务。

在仓库根目录运行 `python -B -X utf8 xgc/acceptance/m3-mouse/scripts/test_transform.py -v` 可独立复查[落盘断言](scripts/transform_check.py)。用当前港口场景检查错目标、额外写入、遗漏与重复提交。真实命中、拖动和画面仍需[实窗复跑](#复跑)。

## 游戏统计与选帧

按[游戏画幅与安全区](#游戏画幅与安全区)设置环境。从仓库根目录执行以下测试。无渲染时确认等待提示，右侧停靠、最大化、关闭找回均不改工程。在 Dawnline 三档对照 `game`、`scene`、`profiler` 和 `paused` 截图，核对两台相机的纹理尺寸及 HUD 计数。冻结后选帧，前移再后移回到原帧。清空再记录，暂停重绘不增加样本，连续两次单步各更新一次，停止恢复原世界。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored hierarchy_tests::stats::
```

## 试玩与玩家菜单隔离

沿用[画幅复验](#游戏画幅与安全区)的工程与输出目录。从仓库根目录运行下列测试。在 Ridge 对照三档 `play`、`window` 和 `stop`。试玩工具栏和窗口菜单只提供作者工具，单步后仍能停止并恢复原场景。编辑器个人偏好和工程设置入口均应保留。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored preview_boundary play_controls game_window_hud_and_focus_follow_image
```

再跑[游戏内设置实窗](../README.md#玩家设置)，核对玩家从游戏内保存语言和键位，重开、取消、重置及不同用户与游戏的隔离。编辑器执行 Play、Pause、Step、Stop 后，原玩家设置不变且未创建预览设置文件。

## 暂停字段对照

在仓库根目录执行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib properties::compare::`。[无窗口回归](../../crates/xgc-editor/src/properties/compare/tests.rs)核对映射、枚举和列表的路径身份，空字符串复制、未保存草稿和切场。两帧之间停止并重启试玩，即使场景代次和对象编号相同，也必须重新打开对照。

沿用[游戏画幅](#游戏画幅与安全区)的工程和目录，运行下列测试。Ridge 选 Courier，暂停单步，在三档核对 `paused`、`compare`、`all`、`next` 与 `stop`。观察位置变化与运行时新增的速度，不把新增字段补成编辑默认值。锁定后换选择、搜索和复制两侧值。切场后同一编号也不能复制原场景中的值。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture runtime_fields_
```

Windows 从 `xgc` 运行 [verify_runtime_fields.py](scripts/verify_runtime_fields.py)，用 `--bin` 和 `--out` 指定同次构建与新的证据目录。在独立副本复核步号更新、返回属性、停止后恢复选择和文件不变。

## 游戏画幅与安全区

从仓库根目录按[试玩控制](#试玩控制)构建，使用同一组隔离设置。令 `$exe` 指向该编辑器，`$out` 指向工程外尚不存在的本树目录。第一条用 Cpu，后续用 Window，主屏 96 DPI、至少 1920×1080。先由[实窗脚本](scripts/verify_game_display.py)复制 Dawnline，再把副本交给显卡测试。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- native::desktop::game_display:: game_view::tests:: native::desktop::game_input:: --test-threads=1
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_game_display.py --bin (Split-Path $exe) --out $out
$env:XGC_RIDGE = (Resolve-Path (Join-Path $out 'Dawnline')).Path
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib native::desktop::shot::game_display:: -- --ignored --test-threads=1 --nocapture
```

核对 12 项常规测试和两项显卡测试。实窗按 1280×720、1440×900、1920×1080 各留 12 张图。Ridge 的安全区读数在图像外，勾选一次即显示检查线，关闭后还原画面。两倍像素下向左平移 80、向下 40，重叠区域应逐像素一致。切到 720×1560 检查黑边，返回默认画幅后对照原图、相邻面板以及源工程与副本的文件摘要。

显卡测试另读游戏纹理，检查越界框只影响最后合成。分屏中在横、竖两种画幅分别按适应窗口与放大平移后的位置点按钮。黑边和相邻视口不能接管游戏输入。由 Game 打开 Gizmos、双视口暂停单步时切换安全区和像素倍率仍待复验。

## 试玩控制

在仓库根目录将 `$exe` 指向本树刚构建的 `xgc-editor.exe`，将 `$out` 指向不存在的独立目录。按[同机互斥](../../../tools/README.md#同机验证互斥)隔离配置、缓存和临时目录。编译和工具栏测试使用 Cpu，显卡测试及实窗使用 Window。

```powershell
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor --bin xgc-editor
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-player --bin xgc-player
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- native::desktop::bar::tests:: native::desktop::game_input:: play::tests:: --test-threads=1
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib native::desktop::shot::play:: -- --ignored --test-threads=1 --nocapture
$env:XGC_PLAYER = (Resolve-Path (Join-Path (Split-Path $exe) 'xgc-player.exe')).Path
$env:XGC_WINDOWS_OUTPUT = "$out-parity"
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib native::desktop::shot::game_input:: -- --ignored --test-threads=1 --nocapture
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_playback.py $exe $out
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_window_steps.py $exe "$out-windows"
```

工具栏回归要核对固定步、按键重复、碰撞进入和编辑选择。两项显卡回归必须显式运行，检查重绘前后的步数、世界哈希、编辑相机和两块纹理。用[实窗脚本](scripts/verify_playback.py)打开内置演示，在 1280、1440、1920 三档核对 Play、Pause、Step、Mute、Resume 与 Stop。暂停和单步后步数应保持稳定，停止后客户区应恢复原图。静音按钮变化只证明控制状态，实机声音需另验。

另一个显卡测试必须命中一项。使用含相机、运动网格和静态 HUD 的隔离 Lua 场景，按住 W，第二步同一步内按下和释放空格，第四步放开 W。对照三档试玩位置与世界哈希，并核对播放器实窗和无头回放的 `trace.txt`。逐步比较 1280×720 游戏纹理与两路捕获的 RGBA，三档共 24 次。输出目录必须全新。实窗脚本在 96 DPI、至少 1920×1080 的主屏上运行。检查 Shift+Esc 释放、点击接管、F11 往返和 Ctrl+Shift+P 暂停，再将 Game 拖出。浮窗按住 W 后返回主窗应释放输入，仅切回浮窗不能重新接管。点击同一位置应能接管，收回后仍能停止。前台切换限定在本次启动的两个窗口。

[跨窗单步](scripts/verify_window_steps.py)在两块并排的 1920×1080、96 DPI 屏幕上复验，主屏在左。脚本从 XGame 的 showcase 场景取方块和相机，为每组新建仅运行 Lua 的工程。三档分别以单窗和独立 Game 窗口启动。运行前后比对工程内所有文件的修改时间和摘要，含预建的空项目锁。

- 双窗组先拖出 Game，选择、属性和撤销状态不变，预览不能产生脚本步。按住 W 至少十二步，短按空格一次。不给 W 发送抬键，返回编辑器后应释放。每组仅消费一次空格按下事件。
- 暂停后缩放主窗、恢复原尺寸并切换焦点，脚本步数和画面保持不变。连做四次单步，每次须恰好执行一次脚本更新。方块在奇数步居左、偶数步居右，两窗应同步。恢复运行再停止，整窗回到试玩前的图像。
- 用每组的 `launch.log` 和 `steps.json` 核对步号、模拟时间、输入和单步记录。运行阶段按实际经过时间限制步数上界。两次启动的按键时刻不同，不能直接比较暂停时的绝对步号。固定时刻的世界哈希另用上面的显卡回归核对。

**待验**　按[手柄复验](#场景变换手柄)设置 XGame、截图目录。用同次构建的播放器设置 `XGC_PLAYER`。三档在另存的独立工程中去掉原生插件声明，仅运行内置系统和 Lua。检查开始试玩、释放输入、暂停、单步、最大化和停止六张截图。选择、草稿、撤销和最大化状态都应复原。用固定时钟停在第 1 步，单步到第 2 步，再恢复。另用两个碰撞体核对持续重叠仍标记第 1 步的进入事件。搜索无结果与未运行、没有记录须可区分。

## 原生插件启动与试玩

在仓库根目录按[试玩控制](#试玩控制)构建并指定 `$exe`，按[原生插件试玩](../../docs/modules/编辑器.md#原生插件试玩)准备 `$project` 和工程外的 `$trustFile`，指定尚不存在的 `$out`。仅使用已核实来源的本地样例构建。脚本需 Windows、96 DPI 主屏、Pillow 和 [Window 锁](../../../tools/README.md#同机验证互斥)。

```powershell
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_window_plugins.py $exe $project $trustFile $out
if ($LASTEXITCODE) { throw '插件实窗复验失败' }
```

启动时指定工程或登记的场景，可多次传入 `--trust-native-plugin DLL_SHA256:DESCRIPTOR_SHA256`。不要从待验工程提取摘要作为授权。每次 Play 由宿主重新校验。只读入口检查参数格式，不获得试玩授权。

脚本在三个宽度分别打开组件场景，选中 RustBobber，检查暂停、单步、恢复、停止、再次试玩和关窗。核对 Game、Inspector 位置、启动和销毁日志，以及带授权和不带授权的无头结果、截图和工程文件。缺失、错误和重复授权各验一次。另验工程根目录启动，以及仅在一个临时副本给插件描述追加一个空格后再次试玩被拒绝。Windows 的 DLL 驻留到进程结束，停止后核对实例销毁与编辑状态恢复。独立播放器的轨迹按上面的模块页另验。

## 视口深度与时序历史

在仓库根目录按[试玩控制](#试玩控制)构建并设置 `$exe`，为本轮指定新的 `$out`。Windows 实窗使用两块 96 DPI 显示器和 Pillow。下列测试在[Window 锁](../../../tools/README.md#同机验证互斥)内串行执行。只把当前回归生成的原生场景交给窗口脚本，每个宽度另建工程副本。

```powershell
$dir = (New-Item -ItemType Directory -Path $out -ErrorAction Stop).FullName
$env:XGC_HISTORY_OUTPUT = Join-Path $dir 'fixture'
try {
    cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib native::desktop::shot::history:: -- --ignored --nocapture --test-threads=1
    if ($LASTEXITCODE) { throw '显卡对照失败' }
    python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_window_history.py $exe $env:XGC_HISTORY_OUTPUT (Join-Path $dir 'temporal')
    if ($LASTEXITCODE) { throw '跨窗遮挡错误' }
} finally {
    Remove-Item Env:XGC_HISTORY_OUTPUT -ErrorAction SilentlyContinue
}
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --lib --test taa -- --test-threads=1 --nocapture
if ($LASTEXITCODE) { throw '渲染回归失败' }
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-player --lib -- --test-threads=1
if ($LASTEXITCODE) { throw '播放器回归失败' }
```

两个方块共用同一屏幕中心，首步由 Lua 切场并交换远近。Scene、Game 各与独立渲染器逐像素比较，确认同时显示与轮流隐藏时的首帧、暂停重绘、法线显示、横竖画幅切换和相机预览。日志中 `None` 表示该页未绘制，已绘制的差异数必须为零。另在 1280 档关闭时序抗锯齿复验。

[实窗脚本](scripts/verify_window_history.py)拖出 Game，检查浮窗首次呈现后再采样。两次试玩都须从前景红块切至蓝块，暂停保持蓝块，停止恢复红块。Scene 的选中高亮会改变红块颜色。脚本逐项核对工程文件，保留每档 7 对原图。见[本批记录](ui16-history.zip)。

## 场景辅助线与暂停碰撞

按[手柄复验](#场景变换手柄)设置工程和输出目录。三档都在 XGame 选择 Spinner，打开 Game 和 Gizmos。核对底部和右侧窗口、图标、轮廓、线框与灯光，关闭后仍能点选 Fox。对照开关前后 Game 的实际像素和场景数据。在角色场景的内存副本中去掉脚本并给角色固定速度，依次核对未采样、空、进入、持续和离开。触发器保持金色，重叠时才有绿色角色胶囊。双方可相互定位，隐藏线框不改变 Game 和状态哈希，停止后恢复编辑选择和原场景。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-sim --test collision_inspection
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --lib -- gizmos_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture paused_collision_ gizmos_
```

Windows 实窗从 `xgc` 运行 [verify_contacts.py](scripts/verify_contacts.py) 和 [verify_gizmos.py](scripts/verify_gizmos.py)，用 `--bin` 指向含编辑器的目录，`--out` 分别给两个尚不存在的目录。脚本仅向本次启动的窗口投递操作，退出后比较场景或工程副本。

## 场景着色检查

当前分支执行[双视口离屏对照](#场景显隐与拾取锁)和 `xgc-render` 的 `shading` 测试。下面的窗口操作和 `scene_shading_` 过滤器留待 UI17。

按[手柄复验](#场景变换手柄)设置工程和截图目录。运行双视口测试和[材质读回](../../crates/xgc-render/tests/shading.rs)。三档均选 Fox，核对 `modes` 菜单、角轴旁模式名与 `base`、`normal`、`metal`、`rough`、`uv` 五张图。各通道要能相互区分，Game 必须逐像素不变。最后 `lit` 与 `original` 的 Scene 纹理、选择、世界和撤销状态相同。另在开启 TAA、泛光和曝光的平面上核对四通道值、UV 两色及改写金属度后的新读数。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture scene_shading_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --test shading -- --nocapture
```

## 观察机位与网格

先在仓库根目录运行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib scene_view::`。[无窗口回归](../../crates/xgc-editor/src/scene_view/tests.rs)检查多选分支取景、清空后重选、零尺寸等待、不同缩放下的前后景命中、试玩切场隔离和机位历史。另用 GPU 拾取测试把松键和后续移动放进同一帧，分别从模型移向背景、从背景移回模型。两次都按松键位置选择。UI17 接回视口后复验真实输入。

三档测试沿用[手柄复验](#场景变换手柄)的环境变量。先聚焦 #24、#22 和 #25，最大化再恢复，核对原始视口矩形和属性查询。检查三次后退、前进、Home 以及六向平行拾取线。对照 `both`、`top`、`crate` 和 `grid`。点击 Y 角轴不改选择，隐藏上方箱子后同一位置命中 Spinner，开启网格后 Game 纹理不变。

在仓库根目录运行。将 `$env:XGC_FOCUS_PROJECT` 指向含 `project.xgc` 的 XGame 副本。Windows 的[独立窗口](scripts/verify_navigation.py)另建工程副本并建立空锁文件，按 100% 缩放投递消息。对照操作前后的文件内容、修改时间和两次返回的视口像素。截屏期间保持桌面可用。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture scene_navigation_
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_navigation.py --project "$env:XGC_FOCUS_PROJECT" --out "tmp/nav-$([guid]::NewGuid())"
```

## 场景变换手柄

在仓库根目录执行。港口的桌面鼠标步骤见[复跑](#复跑)。下面的工作区测试只读打开 XGame，直接向 egui 送指针和按键，保存三档 GPU 截图。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_FOCUS_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/handles-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture app::gizmo_tests:: hierarchy_tests::handles::
```

- 对照 `axes` 与 `local`，平台 #13 绕 Z 正转 90°，子项 #14 的 X 箭头向上，拖 0.5 米后 #15 同步移动。核对撤销与重做的整个世界。
- 核对 `turn` 的累计角、步长和提示。Esc 后保持选择，原先可重做的编辑仍可用。再转 210° 松手，对照枢轴相对分支中心的圆周位置。
- 核对 `scale`、`uniform`、`single`。中心菱形和 X 方块分别拖到 1.5 倍，包围盒中心不动，各撤销一次恢复。

## 多选与改父级

先运行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy::tests::`。用[无窗口回归](../../crates/xgc-editor/src/hierarchy/tests.rs)检查折叠后的范围选择、重名和精确编号、按组件筛选、父级返回及编辑与试玩隔离。取消搜索要还原多选顺序，原成员失效时放弃整组。再用层级交互复验同一帧先松鼠标再松 Ctrl，以及拖动中清空又选回同一组对象。前者保留追加选择，后者拒绝旧拖放。

从仓库根目录运行，先将 `$env:XGC_SAVE_PROJECT` 指向准备好的 XGame 工程副本。三档只修改内存，Windows 实窗在新目录创建五对象副本，要求 100% 缩放，测试时会短暂置顶并移动鼠标。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_COMPONENT_PROJECT = $env:XGC_SAVE_PROJECT
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/parenting-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture hierarchy_reparent_ hierarchy_navigation_at_three_widths hierarchy_drag_cannot_resume hierarchy_click_uses_release hierarchy_cancel_search_restores
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor
Push-Location xgc
python -B -X utf8 acceptance/m3-mouse/scripts/verify_parenting.py --out "$env:XGC_WINDOWS_OUTPUT/native"
Pop-Location
```

- 对照 `group`、`cycle`、`blocked`、`over`、`moved`、`undone`。选中 #14、#15 和 #22，拖到 #15 拒绝，拖到 #12 后 #15 仍属于 #14。五项世界姿态逐分量误差小于 0.0001，一次撤销回到原始数据和保存点。
- 负缩放与旋转、旧派生值、孤立分支、空物体、竖屏 HUD、预制体来源、取消、换选和过滤后删除分别回归。实窗检查松手不落盘、保存后父级和世界姿态、撤销与重做的保存字节。

## 对象编辑事务

从仓库根目录执行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- authoring::tests:: hierarchy::tests::`。用[隔离工程](../../crates/xgc-editor/src/fixtures.rs)验证[创建与改名](../../crates/xgc-editor/src/authoring/tests.rs)和[分支删除](../../crates/xgc-editor/src/hierarchy/tests.rs)，无需初始化窗口。原窗口另按[层级空白处创建](#层级空白处创建)、[场景根和行内改名](#场景根和行内改名)及下节复验。

- 创建前检查名称与模型预览。失效时工程清单、撤销栈及世界保持原样。复制实例保留资产编号，单独粘贴子节点保留世界姿态。
- 改名绑定起始实体，切换选择不改写其他行。重新打开同一场景也须拒绝旧草稿和剪贴板。切场景失败则保留当前草稿。
- 删除前列全后代，重叠分支只列一次。选择清空后再选回，原确认仍失效。单叶直接删除，整组操作只需撤销一次。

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

当前分支从仓库根运行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib authoring::tests::`。Windows 上 30 项通过，含[改名专项](../../crates/xgc-editor/src/authoring/tests/naming.rs) 21 项。只在隔离副本中写入。

- 原生场景的 #21 和 #22 同名，改 #22 后一次撤销恢复整个世界。创建多语名称，另存并重开后用小写俄文找到原编号。
- 过滤、折叠或关闭入口后按原编号找回。取消保留父级返回和重做。旧输入、迟到的确认和取消都不能影响同一行的下一次改名。即使编号和原名称相同，重新创建的实体也须拒绝旧输入。
- 场景干净时也要检查待提交名称。保存、另存、试玩、切换工程、退出和写回不能跳过草稿。复用开始改名前打开的确认再试一次。确认名称后写回预制体，核对只有来源变动。另行保存场景并重开，核对最终名称。

以下为 UI17 恢复界面后的验收，当前无头程序不能执行。GPU 用例在内存中改名并撤销。实窗在 100% 缩放下只向本次启动的港口副本投递按键和关闭请求。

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

当前分支从仓库根执行。按[同机互斥](../../../tools/README.md#同机验证互斥)取得 `Window` 锁，将 `XGC_SAVE_PROJECT` 指向当前构建的只读 XGame 工程副本。确认下列三次调用依次通过 8、1、1 项，拒绝无设备跳过。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib scene_view::isolation::tests::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --ignored --exact --nocapture scene_view::isolation::pixels::scene_isolation_picking_and_shading_leave_game_pixels_unchanged
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --test shading -- --nocapture
```

[离屏检查](../../crates/xgc-editor/src/scene_view/isolation/pixels.rs)先单独绘制 Game，再核对每帧双视口。RTX 2060、Vulkan 实测如下。切换五种诊断通道后逐对比较 RGB，任意两种至少相差 582,470 像素。恢复 Lit、退出隔离或取消隐藏时，Scene 与各自基准完全相同。锁定或隐藏 16 后射线命中 12，解除后再次命中 16。工程副本的 51 个文件内容保持不变。

| 离屏尺寸 | 隐藏 16 改变像素 | 隔离 13、16 改变像素 | 多选取景改变像素 | Game 改变像素 |
|---|---:|---:|---:|---:|
| 1280×720 | 20,481 | 559,083 | 93,215 | 0 |
| 1440×900 | 31,910 | 790,785 | 152,087 | 0 |
| 1920×1080 | 45,981 | 1,257,284 | 210,110 | 0 |

UI17 接回窗口后另验以下交互和截图。源码工程只读，换场和发射器隔离用例另建临时场景。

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

当前分支从仓库根运行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy::tests::navigation::`，核对[20 项操作回归](../../crates/xgc-editor/src/hierarchy/tests/navigation.rs)。覆盖 202 行列表中实体槽复用、页外选择、滚动后松键、检索前首行与折叠还原、长编号复制文本、组件撤销和跨世界返回。另用真实射线分别命中模型和背景，确认旧检索不会覆盖新选择。改名后未重绘就删除、筛掉多选成员后重用原删除确认均须拒绝。

以下为 UI13、UI17 恢复后的窗口验收。准备好 XGame 后从仓库根目录执行。命令进入 `xgc`，串行跑交互、布局取样和聚焦复验。GPU 用例只读打开原工程。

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

在仓库根目录执行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- prefab_ops:: prefab_session_`。[无窗口检查](../../crates/xgc-editor/src/prefab_ops/tests.rs)核对成员覆盖、间接变体、新增领号、删除后跨场景解除关联和撤销历史。根位置不写回来源。放置和写回前须重新核对原场景及来源，取消不能领号。多入口产物按[写回验收](../m3-apply/README.md)逐文件比较。

审核操作跟随层级选择，不受检查器固定对象影响。换选后选回、重开相同文件、试玩再停止、撤销再重做都要重新预览。按下后换实例或换审核计划，松开不能还原或提交。重开后必须重读来源，损坏的来源不能继续显示旧卡片。

`cb3b168` 中来源移动后仍能命中旧缓存。现在运行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- links_prefab_` 复核 3 项。移动预制体和元数据后在旧路径保留同名副本，定位应跟随原 GUID。失效或重复的 GUID 不得沿用旧结果。切换目标后旧菜单不能关闭当前结果。另验原放置草稿、选中实例还原、另一实例的修改以及撤销重做。

在仓库根目录运行[实例检查](../../crates/xgc-editor/src/prefab_ops/tests/instances.rs)。Windows 将 `XGC_SAVE_PROJECT` 指向本树准备好的 XGame 副本。去掉 `--include-ignored` 可只跑临时工程。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture instance_session_
```

`67e68c5` 刷新后仍能读到已损坏来源的旧路径。共享实例写回后，原来的差异标记还停在写回方。复验时保留同一份缓存。只编辑草稿时复用来源，刷新、写回、还原、定位或重新预览时，各视图下一次取摘要都要按新来源比较。来源恢复后要能重新显示差异。发生冲突时不得写盘或替换草稿。

XGame 在 1280、1440、1920 三档各检查八次成员顺序、差异和观察矩阵。筛选 `prefab.instance` 后只显示 #22–24，共 3 / 24。把 #24 改名为“柱顶”，仅 #22 和 #24 有差异。定位到 `Prefabs/Pillar.prefab.json`，放置仍关闭。返回后撤销并清空查询，恢复 #21、原世界和机位。核对原工程的文件内容及修改时间。

UI20 接入后再验实窗。检查筛选前后视口和行位置、折叠根标记、成员菜单中的 `core.name.value` 以及来源不可用时的反馈。第一次按 Esc 退出来源，第二次清空层级查询。新页面无需复刻原布局。

完整写回流程另见[预览与确认](../m3-apply/README.md#写回预览与确认)。测量与取舍见[实测记录](../../../Docs/决策记录.md#验证与测量)。

## 层级空白处创建

从仓库根目录运行[创建与取消](../../crates/xgc-editor/src/authoring/tests/creation.rs)和[嵌套引用回归](../../crates/xgc-world/tests/prefab_field_revert.rs)。Windows 上将 `XGC_COMPONENT_PROJECT` 设为当前构建准备好的 XGame 绝对路径。测试只读打开输入，在临时工程副本中操作。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-world --test prefab_field_revert scene_branch_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib authoring::tests::creation:: -- --include-ignored --nocapture
```

Windows 共 16 项。沙盒无命中时取消空对象创建，查询、世界和工程文件保持不变。连续读取五次模型预览，确认后定位 Box，撤销一次，重做并保存。重开后核对编号、名称和资源 GUID。当前样例创建 #39，只改变副本的 `project.xgc` 和 `scenes/sandbox.json`，输入的 51 个文件字节及修改时间不变。重复提交不得多领编号。

以下为 UI17 恢复新入口后的实窗与画面验收。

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
- 实窗锁定 #14，层级改选 #15。执行 `Reset local`，核对父子世界变换和 #15 的局部值。再搜索 `velocity` 添加组件，确保只有 #14 多出默认速度。两步各自保存后撤销，文件摘要须恢复。按 `parent` 筛选并移去父级，保存、撤销、重做及重开，逐项核对两者世界姿态和 #15 的父编号。组件搜索还要拒绝通过 Enter 或点击直接创建无效父级与实例关联。

## 共有字段与重置

在仓库根目录运行。先验证[无窗口字段事务](../../crates/xgc-editor/src/properties/tests.rs)，再沿用[属性目标锁定](#属性目标锁定)的环境变量执行交互测试。三档 GPU 只改内存，保存回读使用独立副本。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib properties::tests::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib property_session_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture inspector_mixed_
```

- 对照 `common`、`compare` 与 `same`。选择 #13 与 #14，展开位置，检查各行编号和坐标。采用 #14 后两行局部值相等。撤销后重置，`zero` 中两个对象的世界位置都回到原点，未选中后代保留局部偏移。
- 在 `names` 搜索共有名称，采用 #13，撤销后子项名恢复。对照 `single` 与 `returned`，单选重置再撤销，世界数据应与打开时相同。
- 内置字段帮助和悬停提示使用英文。检查位置详情显示 **Position relative to the parent**，逐层遍历内置清单，覆盖列表、枚举与嵌套字段。插件说明保留原文。
- 保持按下时撤销再重做，余下拖动消息不得改写恢复后的字段。保存后继续拖动须有独立撤销步。单选重复输入原值须保留重做，派生世界变换拒绝直写，单独存在的世界变换仍可编辑。
- 同编号实例重开、撤销后分叉到相同修订号、来源文件发生变化，均须拒绝旧的字段还原请求。重新展开确认后只用一步恢复整棵子树。
- 另测父子同时修改后保存重开、单轴键盘修改、连续拖动撤销与重做、重复重置无额外历史、父级环整组拒绝、锁定时仅重置锁定对象。

## 双击引用定位

从仓库根目录运行[引用定位回归](../../crates/xgc-editor/src/resource_ops/tests/mounts.rs)。临时工程 4 项检查原始槽位、锁定、同名文件和失效目标。另用已准备的 `XGC_SAVE_PROJECT` 检查 XGame 的 #12、#25、#16，返回后恢复查询，工程文件及修改时间不变。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored inspector_locate_ type_union_filters_selection
```

`2f8ab2a` 中删除文件后仍可按旧索引定位。现在 `Browser::reveal_source` 核对工程清单并刷新目录，按精确路径或原始字段引用查找。文件消失、标识重复或资源目录配置变化时退出临时结果。`leave_source` 返回原目录、选择、筛选与滚动位置。

以下待 UI19、UI20 实窗接入后执行。沿用[属性目标锁定](#属性目标锁定)的环境变量和构建命令。从 `XGC_SAVE_PROJECT` 复制已准备的 XGame，按组件搜索材质字段，使用 100% 缩放。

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

在仓库根目录运行[组件、容器和方法事务](../../crates/xgc-editor/src/properties/structure_tests.rs)，用[共用夹具](../../crates/xgc-editor/src/fixtures/containers.rs)对照界面输入与直接命令。

- 组件目录区分可添加、已有与由层级或预制体管理的项。仅在唯一可添加的匹配上响应回车。锁定后切换选择，增删仍只改被锁定对象。移去父级须保持世界位姿。重选同编号、切场或进出试玩后旧请求失效。
- 列表与子列表从元素描述取默认值。映射按原键比较，含引号和反斜杠的键可单独编辑，重复键不得覆盖。枚举切换一次写入名称与默认载荷。切场前按下的删除按钮不能在新场景抬起后删除同一行。
- 方法参数和键名草稿只属于当前编辑上下文。参数路径的根名、嵌套权限、类型与有限值须有效。读方法、无变化和失败调用不消耗撤销步。执行写方法只记一次，更新子树后可整体撤销。事件列表只提供目标组件允许的事件方法。

准备好 XGame，执行组件选择回归。三档 GPU 截图写入系统临时目录下的 `xgc-component-picker`。核对 Fox 的已有组件、搜索 render 和空结果，逐态检查取消按钮连续 24 帧位置不变。关闭后世界数据与历史不变。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_COMPONENT_PROJECT = (Resolve-Path projects/XGame).Path
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib properties::structure_tests::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib structure_session_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy_tests::components -- --include-ignored
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib method_inspector_screenshots -- --ignored
```

实窗复用本页的[脚本挂载](#脚本挂载与切场)和[音频绑定](#音频绑定与独立试听)流程。用注册名片段检索并回车，核对保存文件与工程、整包运行结果。脚本和音源使用不同副本。

## 字段详情与还原

从仓库根目录在[同机 `Cpu` 锁](../../../tools/README.md#同机验证互斥)内运行。`properties::` 覆盖单选、多选、锁定、嵌套字段和历史。连续调整使用叶字段的步长和范围，直接提交的非法浮点值须拒绝。相同单精度值的十进制输入不能新增修订或清除重做。实窗按键、拖动、提示及截图归 UI18。

Windows 使用本工作树已准备的 XGame。下列测试在临时副本修改实体 8 的旋转速度和实体 9 的浮动幅度，不授予插件执行权限。将 `XGC_PLUGIN_STEP_OUTPUT` 指向不存在的目录，保留第二次操作前后的场景。`plugin_step.py` 与实窗复用同一判据，幅度必须为 `0.65f32` 的精确存储值，场景只前进一步，目标实体修订等于新场景修订。频率与其余对象不变。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_COMPONENT_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_PLUGIN_STEP_OUTPUT = Join-Path $env:TEMP ("xgc-step-" + [guid]::NewGuid().ToString('N'))
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib properties::
if ($LASTEXITCODE) { throw '属性回归失败' }
$case = 'properties::plugins::tests::xgame_plugin_steps_save_only_the_component_scene_without_trust'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --exact --ignored $case
if ($LASTEXITCODE) { throw '原生工程回归失败' }
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/plugin_step.py $env:XGC_PLUGIN_STEP_OUTPUT
if ($LASTEXITCODE) { throw '未生成有效场景对照' }
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/test_plugin_step.py
if ($LASTEXITCODE) { throw '插件字段负例失败' }
```

- 面板交互核对收起、单独展开、重复筛选、调整列宽和复制。还原父节点后检查父子世界位置、撤销、草稿变化和磁盘改值拒绝。
- 项目对照核对嵌套动画事件、GUID 来源、单字段还原和 MCP 的提交、保存字节与撤销结果。
- 三档截图分别展开 Fox 的根运动、混合状态和 Pillar 的位置，检查完整值、只读提示、目标文件和还原值。保持详情开启复查控件位置。关闭后世界和历史不变。

## 复跑

在空闲的 Windows 图形桌面执行，需要 Python 3.12 和 Pillow。脚本只操作本次启动的编辑器，给每个手势创建新项目副本及独立的个人配置目录，输入前检查前台窗口、指针位置和遮挡。默认客户区从屏幕 x=0 开始，双屏可用 `--left 1920` 指定右屏。输出目录必须尚不存在。

```powershell
cargo build --manifest-path xgc/Cargo.toml --locked --offline -p xgc-cli -p xgc-editor
python -X utf8 xgc/acceptance/m3-mouse/scripts/verify.py tmp/mouse-recheck
cargo test --manifest-path xgc/Cargo.toml -p xgc-editor --lib gizmo_tests --locked --offline
```

可用 `--width 1440 --mode rotate` 单独复测一项。
使用已构建的 Windows 发行包时，加 `--bin dist/XGC`。输出目录中的 `results.json` 记录构建、输入、无编辑保存和各手势的结果。复核三档时比较同一操作的场景摘要，窗口尺寸不应改变写入结果。截图及保存副本只写入本次输出目录。

## 相机画中画与视锥

在独立 Editor 树使用准备好的 XGame 副本。普通测试按 Cpu 锁运行。显卡读回与 Windows 实窗按 Window 锁串行执行，后者需要 96 DPI 和至少 1920×1080 的客户区。先构建同版 `xgc-editor` 和工程插件，`$env:XGC_SAVE_PROJECT` 指向已初始化的副本。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- native::desktop::camera:: --test-threads=1
$env:XGC_CAMERA_OUTPUT = (New-Item -ItemType Directory -Path "outputs/camera-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --ignored --nocapture --test-threads=1 native::desktop::shot::camera:: native::desktop::camera::
if ($LASTEXITCODE) { throw 'Camera readback failed' }
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_camera.py xgc/target/debug/xgc-editor.exe $env:XGC_SAVE_PROJECT "$env:XGC_CAMERA_OUTPUT/control.json" "$env:XGC_CAMERA_OUTPUT/native"
```

- 普通组检查停用机位、活动相机、无效镜头和视锥裁剪。显卡组匹配四项。静态场景不含 HUD，四种画幅逐字节比较游戏相机与预览，检查四边标记。只改环境、撤销视角、切换到坏镜头和移除固定组件均须刷新。
- 1280、1440、1920 三档各留八张图。检查 `camera`、`filter` 和 `transform` 的镜头、跟随脚本与组件切换，再看 `frustum`、`aspects`、`portrait` 的方向和裁切。三档横竖取景均须报告 `hidden_endpoints=0`。`pin` 中选中 Spinner 后应保留 Main Camera，点击图像重选相机。`closed` 应同时清除预览和视锥。右拖与滚轮不得穿透，检查视口尺寸、世界、历史和未保存状态。
- [实窗脚本](scripts/verify_camera.py)从层级列表点选 #35 和 #16，只向自己的窗口投递消息。先停用相机并保存，再重开并启用。两次均验证撤销、重做和保存前磁盘未变。与未编辑的 `control.json` 比较，每次只可改变 #35 的 `active`、实体与场景修订号。核对[原始记录](ui16-camera.zip)时区分控件树截图与 `camera/disable`、`camera/enable` 两组实窗截图。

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
- 面板操作核对切换刚体、形状、触发器后有效字段和撤销结果。缺少局部变换需主动添加，未知值只提示。半径 0.01 连按下、上键，第一次拒绝零且留在本字段，第二次只增加一步。柱段半高为零的胶囊可预览，负半径圆柱在 Play 前提示实体编号。
- 在 1280、1440、1920 三档各核对八张图。展示场景的 `ball`、`choices`、`capsule` 和 `sensor` 应保留 Bouncer 的球形网格，线框随碰撞形状和触发器切换。在属性面板用 `Show Collider` 隐藏线框，撤销两次后保留重做。再看 `cylinder`、`child`、`ground` 和角色场景的 `trigger`，核对圆柱高 3 m、子级整边长 0.48 m、地面 24 × 1 × 24 m、触发区 1 × 2 × 4 m。

Windows 实窗只操作独立副本。先无改动保存一次作为对照，选展示场景的 #17，属性搜索 `physics`，将球体切为胶囊并聚焦范围。撤销、重做，核对保存前磁盘不变。保存并重开后切回球体，重复验证。每次只应改变 #17 的 `physics.body.shape`、实体版本和场景版本。

## 插件来源与启动授权

当前按[字段详情与还原](#字段详情与还原)复验无窗口属性。授权与实际试玩另见[原生插件试玩](../../docs/modules/编辑器.md#原生插件试玩)。以下图形操作待 UI18 恢复，原版坐标与布局仅供识别操作。

- [无窗口检查](../../crates/xgc-editor/src/properties/plugins/tests.rs)从[同一组声明](../../crates/xgc-editor/src/fixtures/plugins.rs)读取字段、同一插件的组件和当前实例。复核只更新文件状态，拒载记录保持原原因。重开后不能沿用文件检查，也不接受重开前的点击。定位另一实例只更新层级选择，保留锁定对象的搜索。
- 检查器回归用两个同前缀的插件检查声明归属，替换另一插件的库后主动核对须指明出错文件，恢复文件后再核对。核查长路径和拒绝原因复制、无引用、失去选择、步长、默认值、撤销和 MCP 保存一致性。
- 三档 GPU 测试在 1280、1440、1920 宽各留五张图。未授权时核对 `spinner`、`field`、`source`，按 `Esc` 后两栏筛选、字段展开和位置不变。给测试窗口传入样例授权后核对 `bobber` 和 `located`，选择应由 #8 切到 #9，当前值为 0.60 m 和 0.50 Hz。全程不进 Play，逐文件比对工程内容和修改时间。
- [实窗脚本](scripts/verify_plugin_review.py)从 `XGC_EDITOR_PLUGIN_SAMPLE` 复制已准备的 XGame，未设置时使用仓库样例。仅在副本打开 `scenes/components.json`，不传授权。选 RustSpinner，点插件行空白处，重新核对、查看原因，按 `Esc` 返回。再打开并从浮动组件定位 RustBobber。此时点 Play 应提示缺少授权。各步检查测试进程模块列表中没有 `behaviors.dll`，关窗后复核场景与插件文件未变。
- 另取副本，先无改动保存以便对比。从相同入口定位 #9，点击幅度后按一次向上键，确认并打开插件详情。核对声明默认值后返回，撤销、重做、保存、重开。实际值应为 0.65 m，频率不变。整份场景只允许幅度和实体、场景版本变化。

## 粒子编辑与独立预览

在仓库根目录运行。第二组需要 GPU 和准备好的 XGame。执行前后逐文件比对项目内容和修改时间，截图输出目录放在项目外。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor -p xgc-sim -p xgc-world --lib -- particle_ops:: particles:: particle_components::
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_PARTICLE_OUTPUT = (New-Item -ItemType Directory -Path "tmp/particles-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --ignored particle_preview_at_three_widths
```

- [无窗口回归](../../crates/xgc-editor/src/particle_ops/tests.rs)核对每帧最多追 12 步、重复布局、倒退时间戳、暂停与回退。改参数后重算到暂停帧，撤销恢复原四边形。锁定、改选和取消分别核对配置原文。替换场景后，即使编号和原文相同，也不能复用旧输入或预览。
- 面板回归检查寿命端点、透明度为零时的线性颜色、相邻大整数种子、形状与混合、原文显式应用、世界变换缺失和撤销。手写配置有未知字段、越界值或语法错误时，禁止用扩展控件覆盖。拖动到起点、单步、切换选择和进入 Play 时检查当前帧、存活数和预览清理。
- 在 1280、1440、1920 宽各核对 `smoke` 和 `torch`。以展示场景两个混合方式不同的发射器为参照，独立模拟整场的粒子系统 120 步。每个对象两次定位至 2 秒，逐个比对四边形位置、半边长、颜色、混合和顺序。确认聚焦按钮与视口矩形稳定，`-color` 图能看到起止色，`-stop` 图中没有粒子。场景、撤销栈和游戏粒子均不变。
- Windows 实窗只操作副本。先无改动保存作为基准，层级搜索 `Smoke` 后回车，预览、暂停、聚焦、重播。属性搜索 `blend`，将透明改为叠加，撤销再重做。保存前副本文件不变，保存后只允许 #34 的配置中混合方式和实体、场景版本变化。重开检查混合方式，并确认预览不会自行启动。

## HUD 画布与六语排版

在仓库根目录运行。第二组需要 GPU 和准备好的 XGame。把截图放在项目外，运行前后检查工程所有文件的内容与修改时间。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- hud_ops:: hud::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-player --lib -- localized_hud::
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_HUD_OUTPUT = (New-Item -ItemType Directory -Path "tmp/hud-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --ignored hud_canvas_at_three_widths
```

- [画布事务](../../crates/xgc-editor/src/hud_ops/tests.rs)和手柄回归在中间有普通实体的父链上检查裁剪、遮挡和隐藏。试按和移动都要保留场景灯光，撤销后松开旧拖动不能覆盖重做记录。按住 Shift 拆分锚点，当前画幅矩形不变，父框两轴增加 200 像素后子项宽高各增加 100。失焦、改选、修订改变均不能提交旧手势。
- 面板回归检查添加布局、撤销、单份静态文字、词条错误、文字溢出和父级裁剪。三档 GPU 测试打开 `showcase` 的 HUD.Title，依次点六个语言行，用独立渲染器重新读取工程键位和词条，把静态游戏纹理与编辑画布底图作逐字节比对。语言代码命名的截图包含编辑框，检查框外手柄和换行。切换时视口、原始世界、撤销栈不变。
- `drag` 图中位置从 (40, 34) 移到 (68, 42)，松手前世界不变。一次撤销后拖右边将 308 像素缩到 92，`overflow` 应指出溢出。再撤销并拖锚点到父框中心，`anchored` 的偏移改变但标题原位不动。取消新拖动保留重做。点击提示文字后查看 `actual` 的默认按键和 `vertical` 的 720 × 1280 游戏画面。动态文案、改键和实际点击另按[六语界面](../README.md#六语界面)复验。
- Windows 实窗只操作临时工程副本。无改动保存一次作为对照。搜索 `Title` 后回车，打开画布，在 **Game text** 选择 `ru` 并点 **1:1**。改选提示文字再选回标题，向右拖 12 像素、向下拖 4 像素。检查画布、撤销与重做。保存前文件不变，重开后 #27 的两组偏移为 (28, 14)、(336, 44)，对照场景仅允许这两处和实体、场景版本改变。

## 工作窗口

框架迁移按[重构计划](编辑器框架重构.md)接续。验证焦点、单步与视图切换时看[窗口联合复验](编辑器窗口交接.md#双视口复验)。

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

- 工作区复验检查压缩路径复制、撤销和删除不可用、开始试玩和暂停前的单步提示。检查三档 `menu-*`、`level-*`、`closed-*`、`picked-*`。连续开合资源栏五次，点击 Spinner 并切到右侧属性，应看到同一对象且视口仍在。快速换行不会聚焦，双击同一页签才放大，重复双击恢复。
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
- GPU 回归用无插件的临时关卡对照独立播放器的三步世界哈希与完整 RGBA。按固定时间检查 Lua 计数、暂停单步、转动视角和停止恢复。另在无相机场景切换竖屏、缩放，检查按钮、黑边和日志搜索时的按键释放。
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

- 编辑器回归在临时目录创建混合语言节点，保存到非英文文件名，重开并搜索。验证禁用交互、显式添加组件和一次撤销。命中检查对照父级裁剪、上层遮挡和实际命中。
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

交互测试只读打开 `showcase`，在上述三档窗口中依次测试 Fox（25）、Pillar（22）和 Top（24）。每次从 Home 机位开始，按 F、双击层级行、双击模型应得到同一机位。逐一核对目标边界、三轴手柄、世界数据和编辑状态。在 `$env:TEMP\xgc-focus` 查看九张 `focus-宽度-实体号.png`，确认 Fox 从鼻尖到尾巴完整入画，Pillar 包含三层，Top 能单独放大。

## 从空目录到两个场景

**UI02 可执行。** [清单回归](../../crates/xgc-editor/src/scene_ops/tests/projects/catalog.rs)先复现 `0a38286` 的三种误操作。第二次拖动开始后，前一次仍能提交。移除再加入某行后，旧行号能移动别的场景。两次保存把入口改回原值后，旧草稿又能新建场景。现在只有当前拖动可以提交一次，保存清单变更后旧草稿立即失效。切换当前场景不丢清单草稿。取消、无变化保存、同名未登记文件与外部修改分别核对文件、编号、选择和历史。

在仓库根按[同机互斥](../../../tools/README.md#同机验证互斥)使用本树工具。Windows 在隔离配置下准备[原生 XGame](../../../README.md#编辑项目源码)并指定 `XGC_SAVE_PROJECT`。示例只读，两个输出目录均须为空。工程名中的 1280、1440、1920 在本轮分别标记按名称下移、拖到行后与拖到行前，实窗尺寸留待新工作区验证。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- scene_ops::tests::projects::
if ($LASTEXITCODE) { throw '工程回归失败' }
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-cli -p xgc-editor -p xgc-player --bins
if ($LASTEXITCODE) { throw '构建失败' }
$kit = (Resolve-Path xgc/target/debug).Path
$root = (New-Item -ItemType Directory -Path "outputs/UI02/scenes-$([guid]::NewGuid())").FullName
$env:XGC_CREATE_OUTPUT = (New-Item -ItemType Directory -Path "$root/dual-scene").FullName
$env:XGC_ORDER_OUTPUT = (New-Item -ItemType Directory -Path "$root/order-scene").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --ignored --nocapture catalog_session_xgame_
if ($LASTEXITCODE) { throw '生成工程失败' }
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_projects.py $env:XGC_CREATE_OUTPUT "$root/dual-check" --bin $kit
if ($LASTEXITCODE) { throw '双场景验证失败' }
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_order.py $env:XGC_ORDER_OUTPUT "$root/order-check" --bin $kit
if ($LASTEXITCODE) { throw '四场景验证失败' }
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/test_order.py
if ($LASTEXITCODE) { throw '回放负例失败' }
```

[双场景](scripts/verify_projects.py)默认进入索引第二项，显式改入口只改变重开选择。[四场景](scripts/verify_order.py)入口没有索引，仍能按登记名启动。三个空世界哈希相同，逐帧核对步号、代际、场景名与状态。原生工程和独立包共 48 段，每段 60 帧。原脚本仅比对双场景末帧，曾放过第 30 帧的错选与状态偏差，[负例](scripts/test_order.py)现覆盖两者及漏步。

**实窗待验。** UI21 在三档尺寸验证新建、最近工程、同名目录、失效重定位、重新指定入口与重启。验证新工程方向、跳跃和 Lua 重绑，另见[组包回归](../../crates/xgc-cli/tests/native_project_check/localization.rs)。UI22 复核拖动提示、越界、Esc、边缘滚动、停靠、最大化及无索引入口。UI24 在副本上跨进程重开，Play 时阻止编辑，Stop 后只保存当前场景。两个脚本的 `--windows` 仍待接新操作，旧坐标和截图不作为页面目标。

## 从空目录制作收集关

**UI02 可执行。** [收集关模板](../../crates/xgc-editor/src/scene_ops/project/Collect.lua)在有进度时先记录作者当前的变换。`e8084b0` 续玩会把星星缩回存档时的大小，改线后还会丢失飞船的起始朝向。现在只在路线一致时恢复飞船进度。移动起点或目标后从新布局开始，点亮下一颗才更新存档。越界时检查脚本行号与原存档字节。

在仓库根按[同机互斥](../../../tools/README.md#同机验证互斥)运行。Windows 使用隔离的个人配置、临时目录、可用的硬件 GPU 及装有 Pillow 的 Python。先跑[操作回归](../../crates/xgc-editor/src/scene_ops/tests/projects/collect.rs)。含越界和字形共 7 项默认通过。再用本树构建的工具、播放器与启动程序检查[三档离屏画面](../../crates/xgc-editor/src/scene_view/isolation/pixels.rs)。输出目录须全新。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- collect_level_
if ($LASTEXITCODE) { throw '收集关回归失败' }
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor -p xgc-cli -p xgc-player --bins
if ($LASTEXITCODE) { throw '构建失败' }
$work = (New-Item -ItemType Directory -Path (Join-Path $env:TEMP ('collect-' + [guid]::NewGuid()))).FullName
$env:XGC_COLLECT_OUTPUT = (New-Item -ItemType Directory -Path (Join-Path $work 'projects')).FullName
$play = Join-Path $work 'play'
$kit = if ($env:CARGO_TARGET_DIR) { Join-Path $env:CARGO_TARGET_DIR 'debug' } else { 'xgc/target/debug' }
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --ignored --nocapture --test-threads=1 collect_level_pick_play_and_restore_at_three_widths
if ($LASTEXITCODE) { throw '三档离屏检查失败' }
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_collect.py $env:XGC_COLLECT_OUTPUT $play --bin $kit
if ($LASTEXITCODE) { throw '回放失败' }
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/test_collect.py $play
if ($LASTEXITCODE) { throw '反例漏报' }
```

忽略用例须恰好通过 1 项。三档各从空目录创建一个游戏，使用当前表单和场景射线命中 `Star.1`。按 W 后第 58 帧尾焰遮挡星心，第 68 帧重新命中目标。核对点亮前后的颜色、存档实体与停止后的画面和选区。改成横线后只按 D 即可通关，另存副本须使用新游戏 ID 和独立进度。

[回放脚本](scripts/verify_collect.py)检查三份工程，导出第一份并核对启动程序、脚本、六语文本与键位。原生工程和独立包各跑完整路线，再换目录，收一颗后退出，重开通关，再重开按 E 清零。逐字节比对四段轨迹、十张截图与四次存档，核对工程与安装目录的文件摘要和时间戳。[八项反例](scripts/test_collect.py)只在内存中替换记录，覆盖空白轨迹、重复步号、错误场景、截断或错用截图、空存档和错误实体。

**UI21、UI24 待验。** 实窗操作仍需覆盖模板选择、点击星心、改线、保存、试玩和另存。原版 `collect_level_at_three_widths` 和 `template_first_frames_at_three_sizes` 的窗口断言留待新入口复验。逐像素比较三种模板的预览和新建后的游戏相机，复核 `Ctrl+P` 长按、输入聚焦、暂停后停止。人工任务见[制作第一关](../../docs/user-guide.md#用收集关制作第一关)，[干净目标机交接](../dawnline/README.md#目标机交接)另验。

## 资源选择工作窗口

先从仓库根目录运行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib resource_ops::tests::`。[无窗口回归](../../crates/xgc-editor/src/resource_ops/tests.rs)直接检查字段、脚本列表、资源标识、预览内容、清单和历史。重开同一场景后再用旧选择器提交或移除应失败。浏览器重建索引不能改变已预览的 GUID，只有显式刷新候选或重选才接受新身份。刷新不能把脚本写入已移位的槽位。

另核对延迟单击、隐藏后找回和跨试玩拒绝。首次点击后先换选再返回也不得打开旧字段。双击截止时刻归双击，过期单击只打开仍有效的原字段。隐藏后按原候选和查询返回，改绑前核对 Inspector 实际目标。模型输入的替换、取消、重试和清单保护见[创建回归](#层级空白处创建)。

[改绑与修复回归](../../crates/xgc-editor/src/resource_ops/tests/bindings.rs)含 7 项临时工程和 2 项原生工程操作。设 `XGC_SAVE_PROJECT` 为已准备的 XGame 副本绝对路径。各用例自行另存再写入，核对原件的路径、内容与修改时间。仅跑临时工程时去掉 `--include-ignored`。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored resource_ops::tests::bindings::
```

在 `cea0be7` 复现隐藏前的操作仍可提交材质、换序后的搜索目录仍接受旧音频预览。隐藏后还要用旧引用行尝试跳转，不能关闭恢复出的选择器。复查清单失败时保留候选，工程和历史不变。

以下为 UI19 恢复后的实窗验收。设置 `XGC_SAVE_PROJECT` 为本次准备好的 XGame 副本绝对路径、`XGC_WINDOWS_OUTPUT` 为工程外已创建的空目录、`RUST_TEST_THREADS=1`。资源窗口、引用定位、材质和模型实窗脚本都读取这份副本，脚本和音频实窗另用各自三档测试产出的工程。实窗需要 Pillow 与 100% 缩放，目标目录须不存在。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored resource_window_
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_picker.py --bin xgc/target/debug --out "$env:XGC_WINDOWS_OUTPUT/win32"
```

- 比较三档 `bottom`、`side`、`max`、`blocked`、`browse`、`draft`。试切换、隐藏找回、换选、取消、重新打开。脚本挂载顺序改变后刷新也不得写入。输入名称后检查关窗、切场和替换请求都能找回原稿。
- 实窗打开选择器后保持鼠标静止，检查页签出现。新增实体并保存，对照对象数与地面材质。另按下文四类资源实窗步骤复验取消、保存与体检。双击仍按[引用定位](#双击引用定位)复验。

## 文件依赖检查

当前[依赖回归](../../crates/xgc-editor/src/assets_ops/browser/dependencies/tests.rs)含 8 项临时工程检查。另设 `XGC_SAVE_PROJECT` 指向本树已准备的 XGame 副本，验证 #25 Fox 的两个外链、反向查找、引用定位和返回。只跑临时工程时去掉 `--include-ignored`。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored assets_ops::browser::dependencies::tests::
```

- 查看 glTF 时复用打包器路径规则，越界整份拒绝，内嵌数据不列入文件。重复引用只列一次。删除缓冲后重扫仍能反查模型，返回显示缺失。隐藏或不在索引中的输入不能跳转。
- Lua 只列静态字面量，注明动态路径未知。重扫要复核音频搜索顺序，失败时旧报告不能复制或跳转。切到试玩、重开场景或更改编辑上下文后拒绝旧操作。结果不能作为可安全删除的证明。

以下待 UI19 实窗接入后执行。须核对实际执行的窗口用例和新截图，不能用同名的无窗口用例计数。沿用[资源目录与缩略图](#资源目录与缩略图)的环境及三档截图路径。运行下列测试，核对 `context`、`fox`、`buffer`、`narrow`、`owners`。右键 Fox.gltf，确认来自展示关 #25 的模型字段及 Fox.bin、Texture.png 两项外链。点缓冲反查模型，返回后停靠右侧，打开引用窗口。另测同名右键目标、Lua 缺项与修复、注释与动态路径、越界外链、移除后重扫、报告复制和窗口关闭找回。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored links_fox links_model links_script asset_browser_context_actions
```

## 模型和材质导入

从仓库根运行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib assets_ops::import::`。使用临时工程，检查[单批导入](../../crates/xgc-editor/src/assets_ops/import/tests.rs)与[连续操作](../../crates/xgc-editor/src/assets_ops/import/tests/session.rs)。

- 第一项完成时取消和整批完成后未接收时取消，都不能留下部分结果。保留上批统计。上一轮排队的取消和清缓存不能影响新任务。
- 两份工程放入相同的 Fox 与 Wood。切换工程或重开同一目录时丢弃旧预览、选项、统计及导出路径。刷新后拒绝旧操作，选中的未导入源被移除时不得改选首项。同一工程切场景仍能接收任务。
- 核对 7 项构建、7 项复用、关闭动画仅重建 Fox，清缓存后保留选项。比对工程文件清单、摘要、修改时间和场景。缺失缓冲后恢复原件，重试成功前仍禁止导出。另改 Fox.bin 的首个顶点，核对单项重建、纹理、蒙皮、动画和独立读取。还要覆盖 PNG 损坏、路径越界、输入变化拒写和同名保护，见[构建次数](../../../Docs/决策记录.md#验证与测量)。

UI19 接入实窗后按[三档环境](#资源目录与缩略图)复验。窗口过滤项须实际执行，不能只统计上述无窗口测试。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture assets_ops::import:: asset_import_ docked_windows_leave_room preview_boundary_
```

只读 XGame 的 `all`、`reuse`、`changed`、`narrow` 依次复核 7 项构建、7 项复用、仅 Fox 改为 0 个剪辑、右侧停靠及清缓存。检查首行、Fox、末行纵坐标分离。临时工程的 `first`、`failed`、`recovered` 检查移走缓冲后仍看到原图和 3 个剪辑，恢复后复用。

## 资源引用分组与返回

在仓库根目录运行[引用跳转](../../crates/xgc-editor/src/resource_ops/tests/references.rs)和[来源分组](../../crates/xgc-editor/src/resource_ops/tests/groups.rs)。设置 `XGC_SAVE_PROJECT` 指向本树已准备的 XGame 副本。去掉 `--include-ignored` 可只跑临时工程。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored resource_ops::tests::references:: resource_ops::tests::groups::
```

- XGame 中 Box 有 3 条场景字段和 3 条预制体字段。展开首项到 Pillar #36，定位 #23 Middle 后返回，保留 `box` 与场景分组。两个临时工程交替打开，同一 GUID 分别命中 Box 和 Fox，再回到 Box。对照网格顶点、索引和预览，文件内容和修改时间不变。
- 变体挂载 #55 指向基底 #16。显式覆盖即使与基底同值也要区分，另验实例改值和撤销重做。删除基底并刷新后显示 `Unknown`。换组、隐藏或刷新后，旧行不能覆盖正在查看的详情。
- `ff7744d` 在离开确认期间替换另一场景的实例来源，旧确认仍能通过。用相同模型、相同实体分别改预制体 GUID 或源成员编号，旧行必须失效。来源替换后核对保存和放弃均拒绝，原草稿、历史和磁盘保持不变，取消后返回列表重选可继续。

- 同一脚本用 GUID 和路径分别挂到第 0、2 项。定位第 2 项后，旧选择器不能再清除第 0 项。返回后保留 `sPiN` 查询和场景分组，只读查看。检查器锁在别处时，保留其对象和过滤词。
- 草稿改挂另一脚本，确认切场期间把目标从第 0 项移至第 1 项。保存和放弃均应被拒绝。核对原场景字节、草稿和撤销记录，取消后返回再选新槽位，两条路径分别通过。刷新前的行、重开前的报告和变更身份的资源不能授权跳转。
- 分开核对草稿、其他场景、预制体和已挂载脚本中的音频字面量。注释、动态拼接和未挂载脚本不产生可定位的音频字段。

以下待 UI19 接入实窗。沿用[资源选择工作窗口](#资源选择工作窗口)的环境变量，GPU 用例只读 XGame。逐档核查实际执行的窗口用例和新截图，同名前缀的无窗口回归单独计数。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored reference_group_ resident_panels_narrow_source
```

- 模型反查对照三档 `groups-box`、`chain`、`scenes`、`inspector`、`return`、`prefabs`、`side` 和 `max`。查 Box，展开第一条实例来源，定位 Middle 再返回。检查查询和分组、撤销栈与原世界。临时变体复用基底并嵌套挂载，检查 #55 到 #16 的映射、覆盖值和来源缺失。
- 音频对照 `groups-audio`，切换字段与脚本筛选。缺失脚本、注释和动态路径不得混入已知绑定。参照[试听验收](#音频绑定与独立试听)复验实际包内文件。
- 脚本对照 `groups-script`、重复挂载字形和跳转焦点。在离开提示显示期间移动目标槽位，分别点保存和放弃，检查两次均未切换或改写原场景。取消后返回列表，应能按新槽位继续。
- 实窗可在副本中将 character 场景 #4 的首个脚本临时改为展示场景 #35 的脚本。打开 CameraFollow 反查后从外部还原 character，点击旧结果应留在原关，返回后检查旧结果已消失。

## 从资源放置预制体

在仓库根目录运行[放置回归](../../crates/xgc-editor/src/prefab_ops/tests/placement.rs)。Windows 将 `XGC_SAVE_PROJECT` 指向本树准备好的 XGame 副本。去掉 `--include-ignored` 可只跑临时工程。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture placement_session_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --lib -- picking_respects
```

`1ddd6d5` 的同一预览能提交两次，换预览或退出 Play 后还能用旧操作创建实例。当前只接受一次确认。改路径、取消、换场景和进入 Play 都结束旧操作。坐标无效时保留原文，来源变化时要重新预览。取消后仍能取回同场景的坐标。

点击和拖动各用一份 XGame 副本。三档射线命中 #16，隐藏或禁止拾取后穿透至 #12。以 0.25 m 网格吸附 XZ，根 #39 比接触点高 0.5 m。核对 3 个成员、一次撤销、重做及保存重开。仅 `project.xgc` 和 `scenes/showcase.json` 改变。原工程全部文件内容和修改时间保持不变。

以下为 UI20 实窗待验项。设置 `XGC_WINDOWS_OUTPUT` 为工程外已创建的空目录，各命令的子目录须尚未创建。按新入口更新实窗脚本，核对行为和反馈，页面可重新设计。

```powershell
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_placement.py --project "$env:XGC_SAVE_PROJECT" --bin xgc/target/debug --out "$env:XGC_WINDOWS_OUTPUT/win32"
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_placement.py --project "$env:XGC_SAVE_PROJECT" --bin xgc/target/debug --out "$env:XGC_WINDOWS_OUTPUT/precise" --precise
```

- 比较三档 `start`、`drag`、`placed`、`card`、`hover` 和 `cancel`。检查预览底面、位置提示、实际成员与撤销、重做、保存重开，卡片切换不能挤动邻项或改变视口。
- 精确模式对照 `closed` 和 `open` 的视口、目标投影，再看 `entry`、`invalid`、`exact`、`exact-side`、`exact-bottom`、`exact-max` 和 `exact-reopen`。输入 NaN 后不能提交，改回数值并停靠、取消、找回，坐标应保留。实窗两条路径均在副本里先按 Esc，再重新打开、放置、保存、撤销和重做。
- 在拖动和点击两种模式按 Esc，另测视口外松手、右键、预览后修改预制体再点确认。拒绝时工程编号及世界不变，应能重新预览并提交。实窗再比对路径、时间和文件摘要，保存后执行项目体检。

## 资源目录与缩略图

从仓库根运行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib assets_ops::browser::`。这组[操作回归](../../crates/xgc-editor/src/assets_ops/browser/tests.rs)使用临时工程，另核对[文件扫描](../../crates/xgc-editor/src/assets_ops/browser/tests/scan.rs)与[目录收藏](../../crates/xgc-editor/src/assets_ops/browser/favorites.rs)。

- 搜索 Concrete.mat，再插入排序更靠前的 A.mat 并刷新。旧拖放必须失效，新结果仍是 Concrete.mat。原行号曾误绑 BlueGloss.mat。重开同一路径和更换同路径资源的 GUID 也要分别复验。
- 在带 2010 个填充文件的工程里选中筛选后的材质。清空筛选应返回它的实际行，没换选择时恢复原位置。连同元数据一起移动后刷新，旧路径和选择失效，原 GUID 指向新路径。
- 分别核对脚本追加、替换、音频改绑和材质改绑。错误类型、损坏音频、语法错误、过期或被隐藏的行都不能写字段。切换收藏前重查偏好，禁止覆盖损坏或有外部变动的文件。

用 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib assets_ops::previews::` 核对[缩略图回归](../../crates/xgc-editor/src/assets_ops/previews/capture.rs)。

- 等后台读完红色材质，先将其改成蓝色再刷新。只允许收到蓝色。换工程、重开原目录和筛选到另一行时也要检查旧结果归属。
- 交互帧每次至多派发一个可见项。四张材质共用一次截图的三秒期限。用可控通道复现超时、迟到和断开，超时后不得继续派发。单屏超过 96 项时保留可见项，滚动后淘汰屏外项。
- 修复损坏的 Box 后刷新，核对 168 × 108 投影的背景、覆盖和像素。移走 Fox.bin 再放回，复核缺失路径和恢复。另在带 Ground 的临时工程新增 2100 项，清除筛选后复核 Concrete 的色块、原路径与引用。对照工程文件清单、摘要和修改时间。

以下为 UI19、UI20 接入实窗后的验收。在仓库根目录设置 `XGC_SAVE_PROJECT` 为 XGame 绝对路径，`XGC_WINDOWS_OUTPUT` 为工程外已创建的空目录，`RUST_TEST_THREADS=1`。此组实际走 GPU 和离屏截图。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture --skip asset_browser_steady_query_cost assets_ops::listing:: assets_ops::previews:: asset_browser_ english_browser_header content_search_combines drop_previews_until_confirmation dragging_from_filtered_browser
```

- 按[同机互斥](../../../tools/README.md#同机验证互斥)单独取得 `Measure` 锁后，在仓库根运行 `cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --ignored --nocapture asset_browser_steady_query_cost`，核对固定检索的百次重绘输出。
- 比较三档 `cards`、`list`、`paths` 和 `same`。分别点击 Components 和 Scripts 下的 Spinner.lua，确认完整选择路径。检查模型缩略图、材质基色、不同工程同名材质、损坏后刷新与右键目标。另用四份基色为 `(0.2, 0.4, 0.8, 1.0)` 的材质检查 1440 × 900 截图，在四张可见卡片内合计检查 RGB 三通道分别落在 122–126、168–172、229–233 的像素，须超过 3500 个。
- 对照 `tree`、`resources`、`bottom`、`side`。核对目录收藏、前进后退、最大化后恢复、窄栏筛选和结果计数。另测收藏重启和损坏保护、移除目录后刷新、筛选后未换选择时逐像素恢复滚动位置。比较只读工程摘要与修改时间。
- 在 XGame 副本增加 2,100 个文件，对照三档 `filtered`、`revealed`、`tiles`、`reference`。搜索末尾 Concrete.mat，清空后列表和网格都应保留该材质并显示 Ground 引用。另用临时工程整体移动材质与元数据，刷新后用原 GUID 核对新路径，旧位置和选择必须失效。
- 更换后按下文的[材质](#材质绑定与引用定位)、[模型](#模型绑定与几何复验)、[脚本](#脚本挂载与切场)及音频用例复验反查、取消、应用、撤销和保存。每个 `XGC_*_OUTPUT` 均使用独立已存在的空目录。

## 材质受光对照

在仓库根目录设置 `XGC_SAVE_PROJECT` 为 XGame 绝对路径，`XGC_WINDOWS_OUTPUT` 为工程外已创建的空目录，`RUST_TEST_THREADS=1`。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored --nocapture lit_material_
```

查三档 `concrete`、`blue`、`metal`、`side` 与 `max` 的独立材质球和目标网格。用单独的渲染器按 GUID 拍摄参照，核对两张纹理、关闭粗糙度覆盖后的变化和同路径文件改写。检查 `missing.png`、损坏后拒绝应用、刷新修复和取消。实窗换绑见下节。

## 材质绑定与引用定位

在仓库根目录执行。当前回归检查 Ground 的材质预览、取消、改绑、撤销重做、重开与反查。原生 XGame 见[资源选择工作窗口](#资源选择工作窗口)，重开后应检出 #12 Ground 与 #16 Spinner。未选对象时从资源面板查找异常，预览与取消后逐文件比较路径、内容和修改时间。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- resource_ops::tests::material_ binding_hidden_picker_ binding_changed_material_ finding_a_missing_material_
```

下列三档交互待新窗口接入后复验，需要 GPU 和[已准备的示例工程](../../../README.md#编辑项目源码)。各另存一份工程，保留应用前、预览、应用后与重开的截图。检查 Inspector 第一行能直接选择材质、搜索时视口宽度稳定、预览显示实体覆盖，应用后仍选中 Ground 且地面呈蓝色。撤销应恢复 Concrete，重做、保存并重开后，BlueGloss 应列出 Ground 和 Spinner 两处引用。

```powershell
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_MATERIAL_OUTPUT = (New-Item -ItemType Directory -Path "tmp/materials-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib xgame_picker_at_three_widths -- --ignored
cargo build --manifest-path xgc/Cargo.toml --locked -p xgc-editor -p xgc-cli
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_resources.py "$env:XGC_MATERIAL_OUTPUT-windows"
```

最后一行是独立的 [Windows 实窗复验](scripts/verify_resources.py)，需要 Pillow 和 100% 缩放。只向脚本启动的两个编辑器窗口投递消息。先换为 BlueGloss，再从新进程换回 Concrete，两次都验证取消、保存前文件不变、保存后实体的其他字段不变、正常关闭和体检。结果见输出目录的 `results.json` 和[实测记录](../../../Docs/决策记录.md#验证与测量)。

## 材质参数覆盖

在仓库根目录使用已准备的 XGame。交互用例在临时工程检查字段搜索、字段路径、只读、覆盖位互不影响、坏文件回退及撤销重做。GPU 用例只读打开工程，所有切换都在内存完成。截图输出到系统临时目录的 `xgc-material-override`。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_COMPONENT_PROJECT = (Resolve-Path projects/XGame).Path
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy_tests::materials::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib material_override_at_three_widths -- --ignored
```

三档都在 Ground 上换用 BlueGloss，按 `roughness_override` 搜索并点击覆盖。检查实体保存值不变，材质值与预览相同。观察八帧确认控件不移动。清除引用时核对模型值，逐步撤销回到原始状态。各档再按[只读截图步骤](../../docs/user-guide.md#5-编辑器xgc-editor)检查默认布局。

## 模型比例与剪辑

在仓库根目录设置 `RUST_TEST_THREADS=1`，`XGC_SAVE_PROJECT` 指向本树准备的 XGame 副本。运行[模型预览回归](../../crates/xgc-editor/src/resource_ops/tests/model.rs)并对照渲染采样。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-render --lib model_clip_positions
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored model_clips_
```

- 对照 Fox 的 Survey、Walk、Run 在起点、0.21 秒、末尾的投影和拾取三角形。手动拖到末尾停在末帧，继续播放才循环。重名片段不可播放，隐藏后保留创建草稿，旧窗口事件失效。换模与撤销不附加动画组件。
- 另查 XGame 的 #25。原尺寸约为 25.185 × 79.029 × 154.720，目标缩放为 0.01。分别在 0.2 秒核对三段动作的尺寸，前后比对工程文件内容与修改时间。去掉临时工程目标的世界变换后，验证反射修复、撤销、重做与重开。
- 用下节几何回归复验两个反例。原先默认形变缩略图有 2809 个像素与静止姿态不同，未引用的远处顶点使投影比例从 134.23715 降至约 0.000065。修复后要求图像、取景和标尺分别与对照相同。

UI18、UI20 接入实窗后将 `XGC_WINDOWS_OUTPUT` 指向工程外的空目录，比较三档 `fox`、`walk`、`survey`、`run` 的 Fox 尺寸与标尺，确认取消后世界和历史未变。用临时工程对照 `rest`、`start`、`scrub` 和右侧的 `side`，核对隐藏暂停、换模后拾取包围盒与撤销。真实换模和重新打开见下节。

## 模型绑定与几何复验

在仓库根目录执行。交互回归用临时工程检查搜索目录优先级、拖放与撤销、重开、错误类型、重复 GUID、异常定位及预览后外链丢失。[预览单测](../../crates/xgc-editor/src/assets_ops/geometry.rs)检查无索引网格、旋转、贴图与遮挡。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib hierarchy_tests::models::
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib assets_ops::geometry::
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

## 新建 Lua 脚本

当前[脚本槽回归](../../crates/xgc-editor/src/resource_ops/tests/create.rs)覆盖起草、只读预检和离开保护。临时工程 14 项，另用本树准备的只读 XGame 核对 #35 的原始绑定、文件名冲突及新名称预览。只跑临时工程时省略 `--include-ignored`。

```powershell
$env:RUST_TEST_THREADS = '1'
# XGC_SAVE_PROJECT 指向独立的 XGame 副本
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored lua_create_
```

- 只编译含顶层 `error` 的源码。修改源码使诊断失效。检查后由另一作者占名，再查文件与孤立 `.meta`，确认输入和原件不变。另验脚本根、槽位移位、清单替换与嵌套工程。`Missing/.hidden/Logic` 曾因父目录缺失而漏报，预检应拒绝且不建目录。
- 草稿有输入时尝试切场、换工程、另存、定位引用、关闭或试玩。隐藏再打开仍保留原文。普通场景保存只提交已确认的世界。放弃确认经继续编辑、改字、隐藏或重开后失效。明确放弃才返回原槽位。
- [存储层交接](编辑器框架重构.md#ui02-锁定回归并拆除旧框架)后复验原有 6 项。先让其他进程占用目标，再核对写入拒绝且草稿可改。创建成功只写已登记目录的原文，显式应用后才挂载。检查撤销、重做与保存重开。UI19 用独立 `XGC_WINDOWS_OUTPUT` 核对三档列表、语法检查、停靠、最大化、创建和应用。

## 展开脚本源码

运行[阅读与挂载回归](../../crates/xgc-editor/src/resource_ops/tests/reader.rs)。在仓库根目录设置 `RUST_TEST_THREADS=1`。只跑临时工程时省略 `--include-ignored`。全组要求 `XGC_SAVE_PROJECT` 指向本树已准备的 XGame，输入只读，写回仅在测试副本进行。

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored script_reader_
```

- 混用 CR、LFCR 和 CRLF 时，Lua 报第 4 行。原分行方式找不到这一行，现核对首字节偏移为 26。五行预览应包含第 60 行语法错误。顶层 `error` 只编译，复制所用原文须完整保留换行。
- 长行末尾查找 `sapphire`，双向循环到第 1102 和 1104 行。检查 `İ` 展开、`K` 和 `Π` 对应的原文范围，同一行只计一次。隐藏后保留序号。旧预览曾能刷新并替换阅读中的源码，现须拒绝旧请求。当前阅读器刷新后定位新错误，文件丢失时清掉旧内容。
- 只读 XGame 的 #35，核对 `CameraFollow.lua` 第 15、20 行，重显仍在第二处。副本另对 #16 追加两项，拒绝第 3 行语法错误，仅将中间项换成 Jumper。撤销、重做后才保存，重开后按 `paths[0]` 定位 #17。核对无断开的脚本引用，源工程文件内容和修改时间不变。

UI20 接入实窗后设置工程外空目录 `XGC_WINDOWS_OUTPUT`，对照三档 `source-preview`、`source-reader`、`source-find`、`source-side`、`source-max`。在 Main Camera 查找 `TARGET_NAME`，确认换到右侧时保留第二处命中，最大化再返回后无编辑。临时工程验证长行末尾、重复跳转、复制、顶层报错不执行、磁盘变更拦截和刷新后仅替换中间槽。实窗保存复验见下节。

## 脚本挂载与切场

在仓库根目录检查中间项替换、追加、删除、错误类型、重复 GUID、短路径、重复挂载和预制体反查。跨场景用例定位到第 25 项。[挂载行回归](../../crates/xgc-editor/src/resource_ops/tests/mounts.rs)让两段脚本在启动时分别将 X 写为 10 和 20。原顺序单步得到 20，调序保存并重开得到 10。停止后编辑世界不变。删除首项后只留一条，撤销恢复保存顺序，移除末项得到空列表。通用追加曾写入空字符串，现按列表元素的反射标记拒绝。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- resource_ops::tests::script_ script_mount_ resource_ops::tests::reader:: resource_ops::tests::references:: drop_checks_script_kind
```

以下在 UI19 接入实窗后执行。三档交互需要 GPU 和[已准备的示例工程](../../../README.md#编辑项目源码)。每档在副本中为 Spinner 追加两个临时脚本，选中中间项，检查错误行高亮和禁用的应用按钮，再换成 Jumper。检查撤销、重做、保存重开和按下标定位 Bouncer。输出目录内的截图分别记录列表、语法错误、同名脚本、源码预览、替换、反查和资源面板。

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

在仓库根目录运行。先用工作区回归验证首次挂载、运行时错误、切场、热重载、资源缺失和原生插件拒载。[多挂载回归](../../crates/xgc-script/tests/mounts.rs)检查第二个文件失败时，第一个候选也不能报告成功。

用恢复回归同时触发两个来源。三档截图中，`partial` 在第二步显示一个已恢复的回调和一个持续失败的挂载，底栏只报 1。点 Clear 后的 `pending` 保留第 37 行和来源。修好后 `resolved` 显示第三步恢复，底栏错误数消失。另查热重载候选失败时清空历史，原版本仍有提示。批模块恢复不应归功于单个成员，成功执行 update 也不能解除 start 的故障。

日志交互连续触发三次同一错误再修复。对照三档 `both`、`filtered`、`record` 和 `returned`，核对折叠行计数 3、信息 1、筛选与可选文字。原回调要实际执行成功才能解除底栏告警。另查滚动列表中双击路径、窄栏双击实体、详情返回和不同目标间连续点击。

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

源码对照复核三档 `different`、`missing`、`same`、`tools`。核对原行、现行、文件移走和恢复、个人工具入口。Windows 额外用 rustc 在临时目录生成带空格与中文名的参数记录程序。先改文件，首次点击必须被拦截。刷新后再点击才会启动，检查收到的位置和磁盘原文。

[插件实窗](scripts/verify_plugin_review.py)在 XGame 副本抽查打开、拒载、详情、导入名、复核和返回时的编辑器模块，关窗后复核文件与时间。单元测试另用临时文件造成摘要失配，复核前后复制报告，恢复原件再核对。搜索库路径后返回须保留查询。

[实窗脚本](scripts/verify_play_log.py)在展示场景的独立副本中保留地面、Spinner 和相机，临时新建第四个实体。暂停后从外部保存错误脚本，再单步。分别检查失败记录、#16 的选中行和第 37 行的行号与代码。修复后的更新函数先检查旧状态，再移动方块。恢复后要同时看到新记录、灰色旧标题和绿色恢复步。比较 `initial`、`created`、`stopped` 和 `undo` 四张图中第四行的文字，确认停止后草稿仍在，撤销后恢复三个实体。用 `error` 替换 `line` 调用 `measure` 和 `validate`，即使位置变化正确也必须拒绝。核对正常退出、两份场景原文与 `results.json`。操作说明见[查看 Play 诊断](../../docs/user-guide.md#查看-play-诊断)。

## Windows 关窗确认

完成上面的 Debug 构建后，在 100% 缩放的 Windows 桌面从仓库根目录运行。指定一个尚不存在的输出目录。

```powershell
python -B -X utf8 xgc/acceptance/m3-mouse/scripts/verify_close.py tmp/close-recheck
```

[关窗脚本](scripts/verify_close.py)只向本次启动的编辑器窗口投递 Win32 消息，客户区固定为 1280×720。两份独立场景都先保存 3 个实体，再新建一个实体、请求关闭、取消并继续新建。第二次请求关闭后，保存组应有 5 个实体，放弃组应与 3 个实体的基准文件逐字节一致。两组均应正常退出。输出目录保留场景和 `results.json`。其他分支见[保存与离开场景](../../docs/modules/编辑器.md#保存与离开场景)。

## 音频区间试听

区间用例在临时工程输入 25.125 和 75.250 秒，保存后重开仍绑定完整的 100 秒 WAV，其他声源字段与文件原文不变。设备用例只取低电平脉冲中间的半秒静音，原速一次应停在右端，开启循环后等 720 ms 仍在区间内，隐藏工具后停止。需默认输出设备、GPU 和已准备的 XGame。在仓库根目录运行。

```powershell
$env:RUST_TEST_THREADS = '1'
$env:XGC_SAVE_PROJECT = (Resolve-Path projects/XGame).Path
$env:XGC_WINDOWS_OUTPUT = (New-Item -ItemType Directory -Path "tmp/range-$([guid]::NewGuid())").FullName
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-audio --lib audio_range_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- --include-ignored audio_range_ audition_
```

检查 1280、1440、1920 档的 `range-full`、`range-selected`、`range-side`、`range-max`。从四分之一拖到四分之三后，切换停靠位置应保留选段。复位、取消、换候选和刷新均不产生历史。双声道用例逐样本核对区间外的反向脉冲不会进入末帧、重采样或循环接缝。

## 音频绑定与独立试听

在仓库根目录执行。停止试玩后从日志修复 `gone.wav` 并撤销，检查原音源与历史。文件恢复、清空日志、切换目标、锁定其他对象或保留模型名称时不抢走选择。按[资源选择工作窗口](#资源选择工作窗口)另验原生 XGame，重开后 Click.wav 仅绑定 #16 Spinner，Beep.wav 仅见 Jumper.lua 的脚本引用。下列回归不需要输出设备。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-editor --lib -- resource_ops::tests::audio_ browse_is_read_only_and_broken_audio binding_audio_ binding_hidden_audio_ binding_play_log_ resource_ops::tests::references::audio_
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-sim --test audio
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-audio --lib
cargo test --manifest-path xgc/Cargo.toml --locked -p xgc-cli --test cooked_publish packed_scene_and_lua_audio
```

[总线用例](../../crates/xgc-sim/tests/audio.rs)将主音量设为 0.5、音效静音。单位脉冲直接送主输出时，增益读数和输出样本都应为 0.5，默认音效应为 0。

[整包混音用例](../../crates/xgc-cli/tests/cooked_publish.rs)先运行源世界，打包后移走源码目录，再用宿主从包运行。逐样本对照首步的场景声源、第二步的脚本一次性声音和第三步的静音。检查未引用的第三段 WAV 没有入包。游戏状态哈希不能验证声音。

**参数与运行增益。** [输出回调](../../crates/xgc-audio/src/lib.rs)逐样本核对半速插值、零音量、双速循环和源帧回绕。属性栏用键盘检查音量与速率下界，点值列右端切换循环并撤销。Play 暂停时先检查“等待首帧”，单步后将分贝读数和世界中的增益对照。脚本切场也要等新场景完成自己的第一步。停止后显示“未运行”，历史不变。

**设备与 GPU 待接入后分开复验。** 第一条命令需要本机默认输出设备。用低电平脉冲检查原音自然结束、循环超过一秒、两种试听互切，以及换选、筛掉音源、刷新、查找异常和取消后停止。第二组需要 GPU 和[已准备的示例工程](../../../README.md#编辑项目源码)。每次使用新的输出目录。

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
