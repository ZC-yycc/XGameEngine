# XGC 用户指南

第一次使用 XGC 时，按 [§2.1](#21-一键构建与示例工程) 构建并打开 [XGame](../../projects/XGame/)。CLI 参数、协议与格式见[参考手册](reference.md)。下文命令默认从仓库根目录运行。

## 1. 环境要求

| 项 | 要求 / 本仓库事实 |
|---|---|
| 操作系统 | Windows 10/11 x64（MSVC 工具链，`x86_64-pc-windows-msvc`）。CI 固定 `windows-latest`。 |
| Rust | 使用 MSVC 工具链。[CI](../../.github/workflows/xgc.yml) 固定 Rust 1.95.0。 |
| Cargo | 在 PowerShell 中从仓库根执行。开发命令按默认的 Cargo 输出目录编写。 |
| 网络与依赖 | 构建使用 `--locked` 固定依赖。依赖全部缓存后可加 `-Offline`，直接执行 Cargo 时用 `--offline`。 |
| GPU | 窗口、截图、`gate`、`render-frame` 以及 GPU 测试需要图形适配器。可运行 `xgc gpu-env` 检查。无头固定步回放无需 GPU。 |
| 并发 | GPU 集成测试按仓库约定使用 `RUST_TEST_THREADS=1`，防止并行创建设备时死锁。 |
| 工作区 | 引擎代码与工具见[清单](../Cargo.toml)。[原生行为插件](../examples/behaviors-plugin/Cargo.toml)单独锁定依赖。 |

## 2. 构建

### 2.1 一键构建与示例工程

在仓库根目录双击 `一键构建.cmd`，或在 PowerShell 执行以下命令。依赖已缓存时可在构建命令后加 `-Offline`。

```powershell
& '.\一键构建.cmd'
if ($LASTEXITCODE -ne 0) { throw 'XGC 构建失败' }
.\dist\XGC\xgc.exe check .\dist\XGC\projects\XGame
```

构建成功后打开 `dist\XGC`。双击 `Open-Editor.cmd` 打开随包提供的项目副本，双击 `Play-XGame.cmd` 启动 `package\` 里的游戏。两个启动器使用这次构建固定的插件授权。目录还包含 `xgc-editor.exe`、`xgc-player.exe`、`xgc.exe`、`projects\XGame\` 和构建记录 `release.json`。后续构建会替换发布目录，需保留的修改请在源码项目中完成。签名发布可加 `-PublisherKey <仓库外私钥绝对路径>`，密钥和验签步骤见[发布者签名](#95-发布者签名)。

**编辑源码项目**时先执行下面的命令。它只构建行为插件并在 `projects\XGame\` 生成可打开的工程。编辑器可使用上一步生成的 `dist\XGC\xgc-editor.exe`，也可按 §2.2 构建调试版。

```powershell
& '.\一键构建.cmd' -PrepareProject
if ($LASTEXITCODE -ne 0) { throw '源码项目准备失败' }
$trust = (Get-Content -Raw -LiteralPath 'xgc\target\release\xgame-plugin-trust.txt').Trim()
.\dist\XGC\xgc-editor.exe .\projects\XGame --trust-native-plugin $trust
```

- [项目模板](../../projects/XGame/project.xgc.in)登记四个场景、内容目录和原生插件。构建把[行为描述](../examples/behaviors-plugin/plugin.json)和本次编译的 DLL 放到 `Plugins/behaviors.json`、`Plugins/behaviors.dll`，再把各自的 SHA-256 绑定到 `project.xgc`。执行原生行为需要可信构建给出的授权，项目自带哈希只校验文件身份。
- 两种构建都会优先读取已有的 `projects/XGame/project.xgc`，缺少时才用模板。再次运行 `-PrepareProject` 保留作者的清单修改并刷新插件与摘要。准备提交时，将清单改动同步到 `project.xgc.in`，保留 `@METADATA_SHA256@` 与 `@LIBRARY_SHA256@` 两处占位。生成的清单、DLL 和描述副本无需入库。
- 新增、移动或删除场景、脚本、资源和 `.meta` 时同步[发布文件清单](../../projects/XGame/files.txt)，每行一个项目相对路径。构建只复制列出的项目数据。更新模板后若本机已有 `project.xgc`，先核对并合并两份清单的改动。

### 2.2 调试构建

在仓库根目录执行以下命令。

```powershell
# 只检查类型，最快
cargo check --manifest-path xgc/Cargo.toml --workspace --all-targets --locked --offline -j 1

# 严格 Clippy（仓库硬要求 0 警告）
cargo clippy --manifest-path xgc/Cargo.toml --workspace --all-targets --locked --offline -j 1 -- -D warnings

# 构建 CLI、播放器、编辑器（开发用 debug 二进制）
cargo build --manifest-path xgc/Cargo.toml --locked --offline -j 1 -p xgc-cli -p xgc-player -p xgc-editor
```

已进入 `xgc/` 的终端可省略 `--manifest-path xgc/Cargo.toml`。调试产物默认位于 `xgc/target/debug/`，包括 `xgc.exe`、`xgc-player.exe` 和 `xgc-editor.exe`。上例使用离线缓存，首次联网构建时请去掉 `--offline`。

## 3. 五分钟上手

```powershell
# 用 debug 二进制；先看格式说明与调度计划（不需要项目）
.\xgc\target\debug\xgc.exe schema
.\xgc\target\debug\xgc.exe plan

# 跑内置演示世界 60 帧（不需要项目与资产）
.\xgc\target\debug\xgc.exe run 60

# 已按 §2.1 准备源码项目，使用调试版 CLI 只读检查
.\xgc\target\debug\xgc.exe check projects\XGame
```

- `xgc schema` 将当前内建组件目录写到标准输出，`xgc plan` 给出系统、访问声明和执行顺序。
- 顶层无参数调用或使用未注册的 `--help` 会打印部分用法并返回 2。完整命令表见[参考手册](reference.md) §2。

## 4. 项目体检

```powershell
# 不带路径时检查内建组件目录
.\xgc\target\debug\xgc.exe check

# 目录和清单指向同一原生项目
.\xgc\target\debug\xgc.exe check projects\XGame
.\xgc\target\debug\xgc.exe check projects\XGame\project.xgc
.\dist\XGC\xgc.exe check dist\XGC\projects\XGame
```

- 传目录时要求存在 `project.xgc`。若尚未生成，先按 §2.1 准备源码项目。传单个世界 JSON 时，只按内建组件目录校验世界。含插件组件的场景应检查整个项目。
- 项目体检会校验清单、场景、预制体、实体与父子关系、GUID、路径引用及登记的输入映射，并对引用的 Lua 脚本去重编译。体检不补写 `.meta`、不创建设备或写锁，也不执行插件。
- 完整示例有四个场景、35 个实体、一个预制体和八个脚本。成功时输出 `problems=0`、`check: OK` 并返回 0。读取失败返回 1，发现问题返回 2。按报告的位置检查重复 ID、无效父节点、缺失引用和越界路径。

## 5. 编辑器（`xgc-editor`）

```powershell
# 调试版编辑器打开准备好的源码工程，授权本次 Play
$trust = (Get-Content -Raw -LiteralPath 'xgc\target\release\xgame-plugin-trust.txt').Trim()
.\xgc\target\debug\xgc-editor.exe projects\XGame --trust-native-plugin $trust

# 无头检查或单独生成编辑器界面截图
.\xgc\target\debug\xgc-editor.exe projects\XGame --headless
.\xgc\target\debug\xgc-editor.exe projects\XGame --ui-shot editor.png --ui-size 1440x900
```

- 可传项目目录、`project.xgc` 或单个世界 JSON。`--headless` 与 `--ui-shot` 互斥，`--ui-size` 需与 `--ui-shot` 配合。项目体检和类型目录分别使用 `xgc check` 和 `xgc schema`。
- 编辑器 Play 与独立播放器使用同一份[运行时调度](reference.md)，物理、角色和脚本按相同顺序执行。

### 工作窗口

在工具栏点 **Window** 选择工具，再点一次 **Window** 可收起菜单。窗口高度不足 680 点时，工具列表自动排为三列。工作窗口默认停靠在底部。点页签切换，仍可在上方选对象、编辑或撤销。

- 拖分隔线时，鼠标旁显示面板宽高或两个视图的比例。松手时按指针位置确定大小，移出可调范围时停在尺寸上限或下限。按 `Esc` 或切到其他应用恢复原尺寸。移动页签、改父级和拖入资源时失焦也会取消本次拖放。松手后再用场景快捷键。

- 拖动工具页签、**Hierarchy** 或 **Inspector** 标题，或底栏的 **Content Browser**、**Play Log**。移到工作区左、右或下边，蓝色高亮后松开。目标区原来没有页签也能接收。常驻面板拖到左侧 **Home** 恢复默认位置。左边同时出现 **Dock Left** 时，按高亮文字选择落点。松手前按 `Esc` 取消。
- 视图在中央区调整。拖 **Game** 或 **Scene** 标题到中央区的上、下、左或右边缘。蓝色区域表示该视图松手后的位置。例如将下方的 **Game** 拖到 **Game Above**，就能与上方的 **Scene** 交换。拖到中央 **Join Tabs** 合并为页签。中央区宽度不足 780 点时收窄两侧或使用上下分屏。高度不足 320 点时可用页签。分屏后拖分隔线调整比例，双击等分。
- 在 **Window** 的 **Arrange Panels** 表里找到 **Hierarchy**、**Inspector**、**Content Browser** 或 **Play Log**。点 **Left**、**Right** 或 **Bottom** 把它移入对应的页签组。**Close** 关闭面板，**Home** 找回并放回默认位置。保存个人布局后，重启也会沿用位置和关闭状态。
- **Dock Left**、**Dock Right** 和 **Dock Bottom** 移动当前页签。左、右、底部可以各显示一个工具。把页签拖到另一个标题的左半边或右半边，蓝线指示松手后插入的位置。两侧工具区可以用 **Show Hierarchy** 或 **Show Inspector** 切回原位的面板。窗口窄于 1000 点，或同时打开左右工具区且窄于 1280 点时，工具临时合并到底部，拉宽后恢复原分区。
- 页签排不下时，点 **All Tabs** 搜索本组已打开的工具。**Draft** 标出未提交的修改。点选结果，或仅剩一项时按 `Enter`。无结果或有多个结果时，按回车后可以继续输入。`Esc` 只收起菜单，保留场景选择。左右箭头切到相邻工具，拖动页签时停在箭头上可以翻到隐藏的位置。
- 在工具区内将指针移到正文或标题上，按 `Ctrl+Page Up` 或 `Ctrl+Page Down` 切换本组页签。输入文字、拖动、打开弹出菜单或游戏接收键盘时不切换。
- 点 **Maximize**、双击当前页签或把指针停在工具内按 `Shift+Space` 放大。点 **Restore** 或在文本框外按 `Esc` 恢复。游戏继续模拟，画面隐藏时不收取游戏输入，顶栏仍可暂停、单步和停止。
- **Hide** 暂时收起。在底栏点 **Play Log** 或 **Content Browser** 可切回所在页签并保留查询。面板留在原位时，底栏按钮会收起底部页签组。窄栏查看脚本时用 **Close Source** 回到原筛选。按 `F11` 最大化视口，再按一次或点 **Restore   F11** 恢复。
- 宽度达到 1200 点时可以同时打开 **Content Browser** 和 **Play Log**，拖动两者之间的分隔线调整宽度。查看日志详情时底部让给日志，关闭详情后恢复资源栏。
- **Editor Preferences** 用搜索框查字段或分类，例如输入 `snap`。查看[场景工具偏好](#场景工具偏好)和[个人布局](#个人布局)。
- **Project Settings** 可[编辑工程名、画面、输入、物理层和资源位置](#工程设置)。点 **Open Scene List** 可编辑启动场景和构建顺序。
- **Close** 关闭当前页签。场景列表、工程设置或构建配置有修改时，先保存或点 **Cancel** 明确丢弃。切换、拖动和收起窗口保留草稿，退出、另存工程或切工程前会回到待处理的页签。

### 工程设置

1. 打开 **Window → Project Settings**。可按字段搜索，点只读行复制完整值。停止 Play，等待导出结束，再点 **Edit Settings**。
2. **Project** 可改工程显示名，保留原目录和用于关联存档的 **Game ID**。
3. **Graphics** 可选 ACES 或 Off。关闭色调映射仍应用曝光。**LOD bias** 调整细节层级切换距离，非正值使用首个可用层级。
4. **Quality** 从设备自动值或 Low、Medium、High 开始。可分别指定 MSAA、阴影尺寸和 LOD 倍率。选 **Automatic** 或取消 **Override** 可撤掉对应覆盖。下方显示结合设备能力解析出的默认值，灯光仍可指定自己的阴影尺寸。
5. **Input** 填已有 RON 文件的工程相对路径，点 **Check Bindings** 核对动作、组合键、[手柄](#手柄输入)与轴的正负方向。**Clear Map** 解除引用，原文件保留。用 **New Map** [制作默认绑定](#制作工程输入表)，用 **Edit Copy** 修改已检查的映射副本。更换路径后保存会再次读取文件，若解析失败，可修好文件再保存。
6. **Physics** 选第 0 至 31 层，可命名并逐项勾选允许接触的层。**All** 或 **None** 只改所选层发出的许可。显示 **Blocked by target** 时，切到对方层检查它是否也允许当前层。
7. **Content** 可改模型、纹理、音频、预制体、脚本和可选着色器目录。**Add Search Path** 增加搜索位置，按从上到下的顺序查找。用 **Up**、**Down** 调整优先级，**Remove** 取消收录。请填工程内现有目录，避免重复。保存后刷新资源索引，文件保持原位。
8. 点 **Save Project Settings** 写入工程清单并更新视口。点 **Cancel** 放弃本次工程设置修改。两者都不保存或撤销场景内容。工程设置和场景列表的草稿可从底栏的 **Settings draft**、**Scene List draft** 找回。

另一窗口已改动清单时，编辑器拒绝覆盖并保留输入。先记下要保留的值，取消草稿，处理场景修改后重开工程，核对新值再改。只在同一窗口另改了场景内容时，仍可独立提交工程设置。

### 场景工具偏好

在 **Editor Preferences** 中调整后立即试用。本文中的工具按键指默认键位。

- **Scene View** 和视口工具栏共用吸附开关、移动距离、旋转角度和缩放步长。单击数值可键入，左右拖动可微调。
- **Navigation** 分别调整右键环绕、中键平移和滚轮缩放的速度。**Invert Y** 翻转右键拖动的竖直方向。只影响编辑器的观察机位。
- **Shortcuts** 为移动、旋转、缩放和聚焦选择不重复的字母。灰色字母已分配，悬停查看对应命令。输入文本或试玩时不会切换场景工具。游戏按键仍由工程和玩家设置控制。

以上三组设置一起保存。**Save Tools** 保存到本机，下次启动时自动应用。**Revert** 重新读取保存的值。**Defaults** 在本次会话中恢复默认值，要保留再点 **Save Tools**。底栏会提示读取和写入失败。修复目录权限后可以重试，损坏的文件可以用当前设置覆盖。个人布局另行保存。

### 个人布局

从 **Window** 或 **Editor Preferences → Layout** 切换布局。

- **Level Layout** 把 Hierarchy 和 Inspector 合并到右侧，底部显示工程资源，为 Scene 留出更多宽度。选中对象后点右侧 **Inspector** 切换到属性，点 **Hierarchy** 回到层级。
- **Debug Layout** 同时打开 Scene、Game 和 Play Log。有工程且空间足够时，左下角同时显示资源。**Reset Layout** 回到默认分区。切换预设和重置只影响当前窗口。用 **Window** 找回收起的场景列表或构建任务。
- **Columns Layout** 在宽度达到 1740 点时从左到右排列 Scene 与 Game、Hierarchy 与 Play Log、资源、Inspector。可分别拖动列间边界及日志上边界。缩窄、查看日志详情或打开其他停靠工具时会暂时让出空间。拉宽、关闭详情或收起工具即可返回。用 **Save Layout** 保留此次安排。
- **Save Layout** 用当前分区替换本机保存的一份布局。下次启动自动应用。要永久恢复默认，依次点 **Reset Layout** 和 **Save Layout**。点 **Restore Layout** 放弃本次布局调整，取回已保存的分区。
- 保存内容包括面板尺寸、三个工具区各自的页签顺序及活动项、Scene 与 Game 的分隔比例和活动视图。窗口缩小时尺寸会受限。没有打开工程时，工程专用页签不会打开。最大化、搜索内容、未提交的输入和运行进度不写入布局。此前单组页签的布局文件需重新保存。
- 无法读取时查看底栏。手动恢复失败保留当前布局，启动失败使用默认分区。重新保存可替换损坏的个人配置。只读截图不读写个人布局。

### Scene 与 Game

1. 选中对象，点 **Window → Game**。下方显示游戏相机和 HUD。没有活动相机时采用播放器的俯瞰机位。编辑时可在上方转动视角、移动对象，在下方查看构图，不会启动脚本、音频或游戏时钟。
2. 将鼠标移到 Game 标题栏与 Scene 之间的分隔线，变蓝后拖动，双击恢复均分。中间区域宽度达到 780 点时，可以拖 **Game** 标题到右侧蓝色 **Game Right** 落点，或点 **Right** 并排。**Below** 回到下方。Game 在上方时用 **Left** 切到左侧，**Above** 回到上方。停止试玩后恢复编辑时的方向和比例。点 **Tabs** 切成页签，**Split** 恢复上下分区。空间不足时自动合成页签。点视图标题或按 `F11` 放大活动视图，再按 `F11` 返回。两个页签各有关闭键。分屏时点 **Scene** 标题旁的 × 单独保留 Game，点 Game 工具栏末尾的 × 单独保留 Scene。用 **Window → Scene** 或 **Window → Game** 找回视图。只剩 Game 时也可用 **Split** 恢复分屏。
   1280 宽度下若看不到 **Right**，把 **Hierarchy** 右边线向左拖，再把 **Inspector** 左边线向右拖，直到按钮出现。只想放大画面时，把标题拖到中央的 **Join Tabs**。调整完在编辑状态用 **Window → Save Layout** 保存。

3. 分辨率决定内部画面和 HUD 坐标。**Fit** 适应可用空间，百分比按适应后的大小缩小显示。选 **1:1** 或 **2:1** 按屏幕像素查看，按住中键平移，切回 **Fit** 复位。**Safe Area** 用金线标出检查范围，红框标出越界的可见文字或交互项。**Gizmos** 打开 Scene 辅助线面板。**Mute** 只关闭本次编辑器的 Play 输出。静态预览使用工程的文字和键位，读取失败后修复文件，再点 **Retry**。

   在 **Game → Stats** 或 **Window → Stats** 打开统计。选 **Game camera** 看游戏和 HUD，选 **Scene camera** 对照编辑机位。**Freeze** 固定样本，**Live** 恢复采样。**Inspect Frame** 将这一帧带到 **Profiler**。点选或拖过柱形图，也可点 **Previous** 和 **Next**。**Pause Capture** 只暂停采样，**Clear** 清空并停止采样，**Record** 重新记录。点 **Back to Stats** 返回。

   在 **Window → Profiler** 打开录制后试玩。**Peak Steps** 选中固定步总耗时最长的帧。**Fixed steps** 显示这帧推进的步数及合计耗时，金色标出最慢的已计时阶段。点 **Locate Script** 查看耗时最长的回调所属对象与脚本槽，悬停文件名查看路径。切场、脚本槽变化或批回调没有唯一对象时不能跳转。暂停后点 **Step** 可观察单步。

   **Modules** 可分别关闭或重开固定步与模型计时，已录制的帧保持原样。点 **CPU submit (ms)** 切换图表指标。**Draw calls** 取选中的相机，模型缓存由两台相机共享。用 **Zoom In** 和 **Zoom Out** 围绕选中帧缩放，按住 **Shift** 拖动柱图框定范围。松开鼠标后选中终点帧，按 **Esc** 可取消尚未完成的框选。前后移动和峰值只在当前范围内查找，点图下的 **Peak** 跳转到该指标的最大值。点 **All Frames** 恢复全范围。空位表示没有样本。

   **Peak Submit** 选中 CPU 提交最慢的帧。查看模型读取、解码与上传各自的总耗时和峰值资源。**Capture GPU** 采集并冻结下一帧，可能短暂停顿。展开 **Longest timed pass** 检查各通道的起止时间。回读等待单列。设备不支持查询时仍可看 CPU 采样。若时间戳被其他采集占用，结束后重试。

   点 **Captures** 暂停采样。**Save Capture** 把全部现场帧和当前缩放范围、选中帧、图表指标保存到个人编辑器目录下的 `Profiler`。用 **Search local captures** 筛选，点文件名直接打开，或粘贴 `.xgcprofile` 路径后点 **Open Capture**。已保存的记录显示原始工程、场景、构建与设备。悬停摘要查看完整值。**Back to Live** 返回暂停的现场，点 **Record** 继续。文件损坏时点 **Back to Profiler** 返回先前页面，修复后重新打开。

   调查显示延迟时，按[实窗呈现记录](../acceptance/m3-mouse/README.md#实窗呈现记录)导出报告。点 **Display Trace** 暂停录制，粘贴本地 JSON 路径后点 **Read Report**。用 **Max Upper Bound** 定位首像素输出延迟上界最大的提交，点柱图或空位查看各阶段。没有回报的帧保留编号。**Back to Frames** 返回原来的录制，**Record** 继续。
4. 点 **Play** 或按 `Ctrl+P` 开始。两个视图观察同一个运行副本。**Play Focused** 控制开始时是否把键盘交给 Game。蓝框表示 Game 接收输入，按 `Shift+Esc` 或点画面外释放按键，点画面内取回。按 `Ctrl+Shift+P` 暂停或继续，暂停时点 **Step** 或按 `Ctrl+Alt+P` 前进一个固定步。**Stop** 或再按 `Ctrl+P` 返回原来的编辑对象、机位和最大化状态。
5. **Play copy** 表示当前操作的是临时副本。工具栏显示键盘去向、步号和每个模拟步的毫秒数。右侧列出最近的碰撞、动画或日志事件和发生步号。日志中 **Play has not started** 表示尚未运行，**No Play events** 表示没有保留的记录，**No matching events** 表示当前筛选没有结果。
6. 暂停后选中对象，在 Inspector 点 **Compare**。默认只看差异，取消 **Changed only** 查看全部，**Find field** 搜索完整路径。**Copy Edit** 取开始试玩前的编辑草稿，**Copy Play** 取当前步的运行值。锁定时对照锁定对象。**Step** 更新对照，**Properties** 返回属性列表。换场或运行中新建的对象只提供运行值。

### 试玩中测试切关

在 **Play** 中打开 **Window → Scene Loading**，在目标旁点 **Prepare**，或用 **Prepare Reload** 测试重开当前关卡。暂停时用 **Step** 逐次检查。**Ready** 后点 **Activate**，下一固定步末才切换。此前可点 **Cancel Load**。关闭工具仍保留请求，重新打开可以继续。**Failed** 时检查目标路径、对象编号、字段和资源，修复后点 **Retry Load**。运行时顶部蓝色标签跟随实际关卡，**Stop** 回到原编辑场景。这里的检查不运行候选脚本，也不代表显卡已经上传全部模型。

切到 **Model Cache** 查看当前视口模型。输入路径或 GUID 筛选，点 **Copy** 复制原始引用。悬停容量看字节、最近访问和 GPU 条目，悬停 **Last view wait** 对照等待可见模型时各阶段的耗时。模型内存为 CPU 估算值。后台失败时修复资源，再点 **Retry Prefetch** 提前结束冷却。恢复绘制后，只重试当前机位符合预取条件的模型。点 **Scene Requests** 返回。

### 编辑器语言与内容输入

顶部的 **Preferences** 会打开[工作窗口](#工作窗口)。**General** 中的 **Language** 目前只有 **English**。节点名、工程名、场景名和游戏文字可以混用多种语言。在 **Hierarchy → New → New Empty Object** 输入名称，保存并重开后可以用原文搜索。切换[游戏文字预览](#调整-hud-布局)或[玩家语言](#玩家设置)不会修改编辑器语言。

### 从空文件夹创建工程

在仓库根目录运行 `cargo run --manifest-path xgc/Cargo.toml --locked -p xgc-editor`。也可直接启动已构建的 `xgc-editor.exe`。新工程不依赖 XGame 的行为插件。

1. 点 **Project → New Project**。用 **Browse** 逐级进入目录，也可输入绝对路径后点 **Go**。选中空目录时点 **Use Folder**。要在当前目录下新建子目录，点 **New Project Here**，填写 **Project name**。也可以直接输入完整目标路径或拖入空目录。工程名与最后一级目录联动。请在其他工程和发布目录之外创建。
2. 把首个场景命名为“跳台关”，留空则使用 `Main`。选 **Empty** 从零个实体开始，或选 **Sample** 加入一台相机和一个蓝色平面。核对 **Final folder** 和首场景路径后点 **Create Project**。目录状态变化后点 **Recheck**。工程目录内会生成 `project.xgc`、`input.ron` 和 `scenes`、`Resources`、`Prefabs`、`Scripts` 四个目录。选择 **Collect** 可直接跳到[制作第一关](#用收集关制作第一关)。

   **Template** 下显示所选模板在运行脚本前的 Game 画面、操作、脚本和依赖。**No camera** 表示需要自己添加相机。创建后看底栏的场景路径，点出输入框再按 `Ctrl+P` 试玩。
3. 点 **Entity** 后按 `Ctrl+S`。空白场景中新建的实体只有名称和变换，需添加可渲染组件才能在画面中看到它。
4. 点 **Scenes**，在 **Scene List** 的新场景名称框输入“通关画面”，点 **Save and Add**。新场景会追加到构建顺序，当前草稿保持打开。点新页签开始编辑，保存后点 **Play**，结束时点 **Stop**。

**找回表单。** 在当前工程会话中，关闭或隐藏窗口后可从 **Window → Project Manager** 找回填写的内容。表单底部的 **Cancel** 清空并关闭表单。切换时出现 **Unsaved Changes**，点其中的 **Cancel** 会留在当前场景，保留表单。

**让角色响应按键。** 新工程都会登记[基础键位](../crates/xgc-store/src/project/input.ron)。WASD 控制 `MoveY` 和 `MoveX`，空格触发 `Jump`，E 触发 `Interact`，R 触发 `Rescue`。角色如何响应由[挂载的脚本](#挂载和定位-lua-脚本)决定。要把默认跳跃改成 J，停止 Play，把工程根目录 `input.ron` 中的 `Key(Space)` 改成 `Key(KeyJ)`，保存后重新 Play 并导出。用 `{key:Jump}` 编写[六语提示](#六语界面)，玩家改键后提示也会更新。若已有个人改键，可在设置中恢复默认再验证。

**入口和顺序分开设置。** 点 **Scenes**，用 **Set Startup** 指定下次打开工程的场景。拖动场景名或左侧六点手柄，蓝线标出插入位置。拖到列表上下缘可滚动，按 `Esc` 或松到列表外取消这次拖动。也可用 **Up** 和 **Down** 调整索引。点 **Save Settings** 写入，**Cancel** 放弃整个列表草稿。若其他窗口修改了清单，先保存场景草稿再重新打开工程。

**in package** 统计全部登记场景。**indexed** 只统计能用从零开始的数字索引加载的场景。**Exclude** 移除索引，标为 **By name** 的场景仍会入包，可按名称加载，也可保留 **Startup** 标记。**Include** 把它追加到索引末尾。

### 用收集关制作第一关

1. 直接运行 `xgc-editor.exe`，点 **Project → New Project**，输入一个空文件夹的路径，例如 `D:\Games\拾光`。选择 **Collect → Create Project**。首个场景留空即可。
2. 在画面里点左上方金色星星的中心，或在左侧选 `Star.1`。用 **Move** 的红色箭头向右拖动，绿色箭头调整高度。按 `Ctrl+S`。同样可以移动 `Player` 改起点。
3. 点 **Play**，按 WASD 驾驶小飞船。经过金色星星时它会变绿，每点亮一颗就自动存档。R 回到起点并保留进度。集齐后按 E 或点重玩按钮开始下一局。点 **Stop** 返回编辑。
4. [导出 Windows 独立游戏](#导出-windows-独立游戏)。启动导出目录里以工程名命名的程序，收集一颗后退出再打开，确认能续玩。[试玩与玩家存档](#用户数据与存档)分开保存。

模板使用固定相机。让起点和目标的 X 在 −5.6 到 5.6、Y 在 −2.7 到 2.7 之间，Z 保持 0。保留至少一个以 `Star.` 开头的目标；越界或缺少目标时[查看 Play 诊断](#查看-play-诊断)。移动起点或目标后再玩会从新布局开始，点亮第一颗星时才更新存档。要改速度和收集距离，编辑工程中的 `Scripts/Collect.lua`。要改按钮和提示，编辑 `locales.ron` 的[六语词条](#六语界面)。

### 打开与重新定位工程

点 **Project → Open Project**，输入或拖入工程文件夹或 `project.xgc`，再点 **Open**。编辑器直接打开原文件。要在副本上试改，先[另存工程](#识别和另存工程)。切换前可以保存、放弃或取消离开当前草稿。带原生插件的工程需要通过启动参数显式授权才能 Play，窗口内切换工程后请按本节开头的授权命令重新启动。

**Recent Projects** 列出固定项和最近打开的十个未固定目录。用 **Find projects** 搜索目录、工程名、来源或游戏 ID。列表显示游戏 ID 的前八位，悬停可核对完整值。核对上级目录和来源后点 **Open Recent**。用 **Pin** 固定，**Unpin** 取消固定。Windows 将目录列表存放在 `%LOCALAPPDATA%\XGC\Editor\recent-projects.txt`，无头检查和截图不会写入列表。

搬迁或清单损坏的记录标为 **Missing** 或 **Invalid**。点 **Locate** 选择新位置，成功打开后才替换记录，并保留固定状态。若显示期间换了工程，先取消切换，点 **Refresh**，核对新身份与路径后再打开。

### 识别和另存工程

窗口标题显示工程名称、类型和完整路径。项目栏、最近工程和导出窗口在宽度不足时优先保留末级目录。最近打开过同名副本时，查看省略号之间的父目录来区分来源。悬停可核对完整路径，点项目栏中的路径即可复制当前工程的完整目录，点“Open Folder”定位到当前文件夹。看到金色“Build copy”时，重建可能替换整份工程。各目录的用途见[项目目录指南](../../projects/README.md)。

1. 停止 Play，在任一登记场景点 **Save As**。也能从 **Window → Save Project As** 找回窗口。点 **Browse** 选择父目录，点 **Use Folder** 后修改建议的名字，或直接输入新目录绝对路径，例如 `D:\Games\MyFirstLevel`。目标目录须尚未创建，位于已有工程和发布目录以外。
2. 点 **Review Copy**，核对 **Current project** 和 **Final folder**。用 **Copy** 与 **Skip** 筛选文件。**Draft** 表示当前修改只写入副本。对照 **Copy size** 与 **Free space**，另留足文件系统所需的空间。**New game ID** 使用独立存档。确认后点 **Save and Switch**。外部文件、目标或草稿有变时，保留原会话，处理冲突后重新核对。
3. 标题变为“Standalone”后，当前场景保持打开，撤销历史从这里开始。之后的保存、新建实体和预制体写回使用新目录。下次用编辑器打开新目录会进入原定启动场景，其他场景可从页签打开。

独立工程包含登记场景、内容和搜索目录中的资源、输入配置和登记插件。它不带走构建模板、玩家存档和启动脚本。再次启动时，含原生插件的工程仍需由调用者提供[可信授权](#21-一键构建与示例工程)才能 Play。另存不会更新已打包的游戏。

### 场景工作区

从顶部标签切换已登记的场景。先停止 Play 并保存当前改动。拖动面板分隔线可调整宽度，按 `F11` 展开视口，再按一次或按 `Esc` 恢复。

| 操作 | 用法 |
|---|---|
| 选择对象 | 点视口中的网格或 Hierarchy 行的名称、编号或缩进。左侧箭头只负责展开与折叠。点视口空白处清除选择。右键点行可**Copy ID**，在**Filter**中可隐藏编号列。 |
| 关卡与分支 | 点 **Scene** 行折叠或展开整个关卡，悬停查看路径。折叠时清除选择，搜索或在视口选择对象可重新展开。 |
| 行内改名 | 在 Hierarchy 选中后按 `F2` 或右键点目标行的 **Rename**。按 Enter 或点 **Apply Name** 提交，按 Esc 或点 **Cancel** 取消。名称可以重复，提交只作用于 **Rename #** 所列的编号。切选择、筛选或隐藏后点底栏 **Name draft** 回到原行。 |
| 名称冲突 | 若 Inspector 先改了名称，原草稿仍可复制。取消后重新开始。先处理名称草稿再保存、换场、试玩、导出、撤销或重做场景操作、写回或还原预制体、退出。提交后可撤销，保存场景才写盘。 |
| 临时隐藏与锁定拾取 | 层级行右侧的眼睛隐藏此分支在 Scene 的模型、粒子和手柄。指针图标保留模型，但允许点击穿到后方对象。仍能从层级选择和编辑。金色斜线表示本行设置，灰色斜线表示继承，先恢复祖先再改子项。在 **Filter** 里分别点 **Show All in Scene** 和 **Enable All Picking** 复位。 |
| 隔离显示 | 选中三维对象，按 `Shift+H` 或右键点选中行的 **Isolate Selection**。Scene 只显示这些分支中原本可见的内容。切换选择不会改变范围。再按快捷键，或点 **Exit Isolation** 或 Scene 工具栏的蓝色眼睛退出。Game 不受影响。 |
| 批量锁定拾取 | 右键点选中行的 **Lock Picking** 或 **Unlock Picking**。父子同时选中时只切换最外层根，子项自己的标记保持不变。仍可在层级树里选择，按 `F` 或点 Scene 工具栏取景按钮查看整组。 |
| 作用范围 | 开关仅用于三维 Scene。Game、HUD 画布和工程数据不变。进入 Play 时沿用当前设置，在运行中换关会清空临时开关，Stop 恢复编辑时的设置。重开工程默认全部显示和可拾取。 |
| 新建空对象 | 点 Hierarchy 标题旁的**New**，或右键点树的空白处，选**New Empty Object**。也可按 `Ctrl+Shift+N`。输入名称，按 Enter 创建，按 Esc 取消。 |
| 添加模型 | 打开工程后，在**New**中选**Add Model**。可先在 Content Browser 选中模型，也可把模型直接拖到树的空白处。检查预览，可改名，留空沿用文件名。点**Create Object**放到场景原点，按 `F` 聚焦。 |
| 多选 | 在编辑状态的 Hierarchy 中用 Ctrl 点击增减对象，Shift 从首项连续选择，Ctrl+Shift 追加区间。Inspector 列出选中对象，点一项回到单选，点 **Clear** 取消。过滤或折叠使部分选中行不可见时清空多选。 |
| Scene 框选 | 编辑时在 Scene 中避开手柄、相机预览和方位盘，按住左键向任意方向拖框。松开时仅选择完整落在框内的网格，可选中遮挡后的物体。隐藏、禁选和仅部分入框的网格会跳过。Shift 追加，Ctrl 切换命中项，Esc 取消。 |
| 整组变换 | 多选后展开 Inspector 的 **Transform Selection**。拖动数值或输入米数、角度、正缩放倍率，点对应世界轴的 **Move**、**Rotate** 或 **Scale Group**。负数可反向移动或旋转。**Align X / Y / Z** 将各根沿指定轴对齐到枢轴平均位置。选中父子时子项跟随父项一次。**Reset Steps** 重设输入值，每次操作可用 Ctrl+Z 单独撤销。 |
| 改父级 | 将选中行拖到新父级，拖到 **Scene** 行回到顶层，松手前可按 Esc 取消。父子同选只移动外层分支。三维对象保持世界姿态，HUD 仅在 HUD 和场景根间移动，按当前画幅保持矩形。预制体请移动实例根，不能拖出内部成员、向内部成员挂子项或嵌套实例。循环和零缩放等失败会在状态栏提示。 |
| 删除对象 | 选中后按 Delete 或点工具栏 **Delete**。单个叶节点直接删除，涉及多个对象时 Hierarchy 列出完整分支，包括搜索、折叠或显隐隐藏的后代。核对编号和数量后点 **Delete Branch**，点 **Cancel** 或按 Esc 取消。换选或编辑场景后请重新核对。删除和改父级均可一次撤销，保存后才写入场景。 |
| 复制分支 | 右键点行选**Copy Object**，再右键点空白处选**Paste Object**。也可选中一项或多项按 `Ctrl+C`、`Ctrl+V`。所有选中分支会粘贴到顶层，父子同选只复制一次，包括筛掉或折叠的后代。各分支间的引用指向副本，其他引用仍指向原对象。复制完整预制体保留来源，单独复制其中的子项会脱离原实例。切换场景会清空对象剪贴板。 |
| 原位复制 | 按 `Ctrl+D` 或在层级行上右键选 **Duplicate**，副本保留各自父级。右键点多选以外的行时只复制该行的分支。副本根会自动选中，可接着移动或按 `Ctrl+Z` 一次撤销整批。 |
| 分组 | 选中三维对象，按 `Ctrl+G` 或右键点选中行的 **Group Selection**。新父节点 **Group** 的位置取各独立根的平均位置，同父分支留在原父级下，跨父级的组放在场景顶层。预制体须选实例根。按 `F2` 重命名，或用 `Ctrl+Z` 撤销分组。 |
| 场景差异 | 保存失败时点 **Review Changes** 会取消本次关闭或切换，留在当前草稿。也可从 **Window → Scene Changes** 打开。**Base** 是上次打开或保存的版本，**Local** 为当前草稿，**Disk** 为磁盘内容。按冲突、单边改动或相同改动筛选，也可搜索对象编号、字段或值。**Show Object** 选中对象，**Show Field** 在 Inspector 查找本地属性，检查器锁在其他对象上时先解锁。**Copy Change** 复制这一条对照。返回工作页或点 **Refresh Diff** 可重读磁盘，原字段消失时请重新选行。磁盘损坏时修复后再刷新。评审不覆盖文件，也不自动合并。 |
| 登记原生插件（Windows） | 将同名 JSON 描述和 DLL 放在工程的 `Plugins` 目录。打开 **Window → Native Plugins**，点 **Rescan** 刷新列表并清除旧检查。多项时从 **Select a plugin** 选择，核对两条文件路径。原目标缺失时，放回文件并重新扫描，或手动选择另一项。用 **Review Pair** 查看字段、直接导入名和摘要，再点 **Register Plugin**。登记后可在 **Add Component** 使用新组件。文件变更后须重新检查。登记不会运行 DLL，启动许可须另行提供。 |
| 解除原生插件登记 | 在 **Native Plugins** 选中 **Registered** 项，点 **Check Usage** 检查场景、预制体和内存引用。清理引用后保存并重新打开工程可清空历史，复制其他对象可替换剪贴板。修复无法读取的文件，另查脚本中的动态引用。重新检查后点 **Unregister Plugin**，原始文件仍留在工程内。 |
| 核对原生插件宿主 | 在 **Native Plugins → Review Pair → Host Check** 核对宿主和库的架构、描述符导出及直接依赖。**Copy Host Report** 复制当前报告。看到 **Not in System32** 时按依赖名排查，修复后 **Rescan** 并重新评审。静态检查范围见[宿主检查约定](../../Docs/决策记录.md)。 |
| 搜索对象 | 在 Hierarchy 输入名称、`#15` 这样的完整编号，或用**Filter**选组件。条件可组合，如 `platform t:core.parent`。组件名优先精确匹配，输入片段可查多个组件。右上角显示命中数和总数，淡色的上级只表示所在位置。 |
| 定位或返回 | 搜索框里按上下键预览，按 Enter 定位选中的结果或唯一命中项。也可右键选**Show in Hierarchy**。清空搜索或按 Esc 恢复搜索前的选择、折叠和滚动位置。 |
| 查看父级 | 在 Inspector 点**Parent**或 `core.parent` 里的对象名。点**Back**逐级回到子对象，并恢复当时的属性筛选。 |
| 观察场景 | 按住右键环绕，中键平移，滚轮缩放。按 `Home` 回到场景相机的视角。浏览不会改写游戏相机。 |
| 切回关卡 | 点顶部场景名切换。当前工程会话会分别记住机位、选区、Inspector 锁定、两处查询和树的显示状态。**Save and Open** 保留保存后的视图。放弃草稿或文件内容在外部已改变时，返回该关卡会重置视图。跨场景定位引用时以指定对象和字段为准，保留显隐与拾取保护。 |
| 返回观察机位 | 聚焦、复位、查看相机和改变投影前的机位会保留。点 **Back** 或按 `Alt+Left` 后退，按 `Alt+Right` 前进。也可打开 **View** 选取。新的导航会清除前进记录。 |
| 切换观察方向 | 点左下角带字母的圆点或反向小点切到对应的正交视图。**View → Align View** 可直接选六个方向。点角轴中心或工具栏的 **Perspective**、**Orthographic** 切换投影。 |
| 对齐网格 | 在 **View** 勾选 **Show Grid**。**Automatic** 在透视中显示地面，正交时选择最朝向观察者的平面。也可指定 XZ、XY 或 YZ。网格与世界原点对齐，沿用移动步长，远处合并细线。显示开关与吸附开关相互独立。 |
| 检查材质与 UV | 打开 **View → Shading**。**Base Color** 看纹理和颜色相乘后的基色，**Normals** 用 RGB 表示世界法线，**Metallic** 和 **Roughness** 从黑到白表示实际着色值从低到高。**UV Checker** 每个 UV 单位铺八格，可检查拉伸，缺少 UV 时整面同色。角轴旁显示当前诊断模式。选择 **Lit** 恢复光照、粒子和后处理。Game 保持原样。 |
| 设置场景辅助线 | **Window → Gizmos** 中用 **Scene Icons** 控制图标和大小，**Fade Icons** 设消失距离。搜索组件名并用 **Icon** 和 **Guide** 分开控制图标与辅助线。网格、碰撞体和 LOD 图标默认关闭。悬停查看名称、编号和拾取锁状态，点图标选中可拾取对象。**Scene Lights** 取环境灯，空间音源连接监听者并标出音量衰减至一半与四分之一的距离。**Reset Gizmos** 恢复默认显示。 |
| 检查所选网格 | 在同一窗口分开切换手柄、选中色、轮廓和三角线框。轮廓与线框按当前机位的细节层级和动画姿态绘制，遮挡后仍可看见。超过 32768 个三角形会提示，缩小选择范围再看。 |
| 核对触发与接触 | **Pause** 后在 Scene 选择刚体、坡面或角色，打开 **Collision** 或 **Selected Collider**。尚无采样时点 **Step**。在 Inspector 看步号、触发重叠与实体接触，用 **Select #** 跳到对方。停止后恢复原选择和碰撞开关。 |
| 检查剔除 | 打开 **Window → Occlusion**，保留可见的三维视口并点 **Capture Frame**。选择 **Scene View** 或 **Game View** 对照该帧的网格实例。蓝框表示相机，绿点表示保留，金叉表示剔除，白圈表示选择。悬停查看附近数量。**Direct submission** 表示直接提交，**Sun skips** 累加方向光各级跳过的实例。保留的实例仍可能被遮住。 |
| 定位实例 | 输入名称或完整编号，勾选 **Culled only** 只看剔除项。悬停行查看组号、位置及阴影跳过次数，点击行选中对象。编辑后重新采集再定位，**Clear** 释放快照。若窗口已放大，先点 **Restore**。 |
| 聚焦对象 | 在层级树或视口双击对象，也可以选中后按 `F`。视口保持当前观察方向，框住所有选中分支及其后代的模型，折叠和搜索不影响范围。想单看柱顶就选 `Top`，想看整组就选父级 `Pillar`。没有模型的分支会居中显示首个所选对象的轴心并保留观察距离。 |
| 调整变换 | [场景变换](#场景变换)支持世界和局部方向、中心与枢轴、角度与倍率反馈。 |
| 锁定属性对象 | 点 Inspector 的 **Lock**，再选择别的对象。字段、增删组件和单字段还原仍作用于面板顶部的对象。**Select** 在层级中选回它，**Unlock** 恢复跟随选择。删除锁定对象后可撤销找回。切关清除该关的锁定，**Runtime** 是独立的只读快照，停止后回到编辑目标。 |
| 对照选择 | 工具栏、场景手柄和专项预览跟随层级选择。与锁定目标不同时，预制体 **Apply** 和 **Revert** 标出所选编号。要操作锁定对象的预览，先点 **Select**。 |
| 定位引用文件 | 单选时双击 Inspector 中的模型、材质、脚本或音频文件名，在 Content Browser 核对路径。**Copy Path** 复制工程内路径，**Back to Assets** 或 **Esc** 返回原筛选。单击更换引用。内建模型没有对应工程文件，损坏的引用可单击重新绑定。 |
| 核对引用来源 | 从 **Content Browser** 的 **References** 打开只读反查。用 **Scenes** 或 **Prefabs** 筛选，点 **References** 总数恢复全部。点行首的 **Direct**、**Inherited**、**Override** 或 **Unknown** 核对字段和来源链，点 **Back to list** 返回。**Unknown** 表示来源未能核实。 |
| 从引用列表返回 | 点场景引用行可定位到对象及字段。若 Inspector 锁定了另一对象，先在层级确认新选择，再点 **Unlock**，原面板的查找词会保留。点底栏 **Back to references** 重新读取列表，恢复查询、候选和分组。若另一场景已改动目标字段，取消切换后再返回核对。 |
| 比较和编辑多选 | 解锁 Inspector，按 Ctrl 或 Shift 在层级中多选。搜索共有字段，点字段名或 **Mixed** 对照每个编号。**Use #** 将这一行的整个值应用到全部对象。**Edit from #** 指明编辑起点，修改位置的一轴保留各自其余两轴。连续拖动用一次 **Undo** 撤销。点上方对象名回到单选。 |
| 批量更换资源 | 展开共有的 **Material**、**Model** 或 **Audio clip**。点 **Select** 开头的按钮，或从 Content Browser 拖入同类文件。点对象旁的文件名可用它作候选。在 **Resource Picker** 点对象数量核对名单。**Apply** 替换，**Clear Reference** 清空引用，**Cancel** 放弃。撤销一次恢复整组。 |
| 共同挂载脚本 | 展开 **Scripts**。**Add Script** 向每个对象末尾追加。**Script 1** 等按钮只列出各对象都有的位置，可替换或 **Remove Script**。各对象的其他挂载和顺序保留。 |
| 找回资源目标 | 换选后点 **Reselect** 清除层级筛选并恢复原选区，再决定是否应用。若对象已编辑或挂载移动，重新打开字段。若候选文件改变，点 **Refresh** 重新核对。 |
| 重置字段 | 在单选字段详情或多选对照中点 **Reset Field** 恢复组件声明的默认值。预制体的来源值见下方 **Compare Prefabs**。**Compare only** 表示需按对象查看或通过专项工具修改。 |
| 按实例还原 | 多选预制体成员，展开共有的名称、位置或其他可还原字段，点 **Compare Prefabs**。左列 **Instance** 是当前值，右列 **Source** 是各自来源值，悬停可核对完整路径和成员编号。**Includes root placement** 表示会移动实例根。**Back** 返回，**Revert Field** 只还原有差异的对象，**Undo** 一次撤销整组。来源变化后用 **Refresh Sources** 重查。 |
| 还原资源 | 展开 **Model**、**Material**、**Audio clip** 或 **Clip**，点 **Compare Prefabs** 查看各自的来源。悬停核对完整路径和引用。**None** 表示清空。换入变换剪辑会归零时间，按文件设置时长并重置基准姿态。清空时保留基准姿态，时间和时长归零。 |
| 还原脚本 | 展开 **Scripts**，点 **Compare Script 2** 等按钮核对指定挂载位置。只替换这一项，保留其他项的顺序和重复项。任一对象对应的来源缺少该位置、文件无法读取或出现语法错误时，先修复，再点 **Refresh Sources**。 |
| 添加组件 | 选中实体，点 Inspector 的 **Add Component**，按名称或分类搜索，如 `lua` 或 `audio`。单击所需项。只有一个可添加的匹配时可按 Enter。**Added** 表示已有，**Managed** 表示需通过层级拖放或预制体放置创建关联。Esc 取消，添加后可用 Ctrl+Z 撤销。移除普通对象的 `core.parent` 等同于拖到场景根。 |
| 调整属性 | 在 Inspector 搜索组件、字段或分组。点组件标题折叠，右键选 **Expand Only This Component**。搜索框旁可全部收起或展开。清空搜索回到原折叠和滚动位置。拖动两列之间的空隙调整列宽，双击复位。拖动数值调整，单击数值可键入。 |
| 浏览资源 | 按 `Ctrl+Space` 或点底栏开关 **Content Browser**。首次展开前显示 **Not indexed**，随后显示上次扫描的文件数，筛选不改变总数。点 **Refresh** 更新，`+` 表示超过索引上限，**Partial** 表示部分目录无法读取。**Folders** 展开目录，在目录树或上方路径切换范围，用 **Back** 和 **Forward** 回访，**All Assets** 返回全部。**Pin** 和 **Unpin** 管理此游戏在本机的收藏。 |
| 搜索资源 | 搜索相对路径，在 **All types** 可勾选多种类型。计数显示命中数和已收录数，末尾的 `+` 表示仍有文件未收录。**Reset** 清空文本与类型并恢复原滚动位置。过滤隐藏的选择不用于反查和新建模型。 |
| 预览资源 | **List** 看目录，**Grid** 看缩略图。同名项附带可区分的目录。模型按静态姿态显示，材质显示基色。**Preview failed** 可悬停查看原因。外部变动或修复后点 **Refresh**。右键 **Copy Path** 复制项目内路径，**Show Folder** 清除筛选并定位到文件目录。 |
| 更换引用 | 单击属性里的资源字段打开 **Resource Picker**，双击文件名定位。**Window → Resource Picker** 找回隐藏窗口，关闭后重开可选类型查看引用。切换检查对象会禁用写入，选回原对象可继续。对象已修改时请重新点字段。**Refresh** 更新文件和引用列表。 |
| 保留模型名称 | 在 **Add Model** 输入名称后可以隐藏窗口。点底栏 **Model draft** 找回，点 **Create Object** 创建或 **Cancel** 放弃，之后可切场、启动 Play 或退出。 |
| 放置预制体 | 把预制体文件拖到 **Scene**，也可选中后点卡片或列表的 **Place**，或右键选 **Place in Scene**。蓝色预览显示实例的网格或外框，十字标出落点。松手或单击确认，Esc 取消。隐藏、禁止拾取的表面不参与放置，未命中时尝试 Y = 0 平面。 |
| 调整落点 | 吸附使用移动工具的米制步长，只调整 X 和 Z。提示显示根位置。有模型时将最低点对准表面高度，无模型时使用根轴心。确认后选中新根，整组可一次撤销。来源有变化时重新点 **Place**。 |
| 精确放置 | 在预制体卡片或列表点 **XYZ**，也可右键选 **Place at Coordinates**。通过 **Prefabs** 或 **Window → Prefab Placement** 找回窗口。手填资产路径或 GUID 时点 **Preview**。输入以米为单位的世界坐标，也可用 **Use #** 复制所选实体位置或用 **Origin** 归零。核对根轴心和网格后点 **Place at XYZ**。此模式不吸附，不补底面高度。换源后需要重新预览。 |
| 移动参数窗口 | 拖标题移开窗口，点 **Dock Right** 或 **Dock Bottom** 停靠，用 **Float** 返回悬浮。取消放置后可在同一工程继续使用上次输入。 |
| 编辑场景 | `Delete` 删除所选实体，`Ctrl+Z` 撤销，`Ctrl+Y` 或 `Ctrl+Shift+Z` 重做，`Ctrl+S` 保存场景。编辑文本时快捷键由输入框处理。 |

### 场景变换

在 Scene 中选中一个可拾取的对象。**Pivot** 使用对象轴心，点一下改用 **Center**，取该分支所有模型的包围盒中心。分支没有模型时仍用轴心。再点 **World** 或 **Local** 切换世界方向与物体自身方向。窄视口在 **Axes** 中切换。

- **Move**（默认 `W`）沿箭头移动。开启吸附后，世界模式把拖动轴上的基准点对齐网格，局部模式按起点计算位移步数。
- **Rotate**（默认 `E`）沿对应颜色的圆环旋转。正侧面看环较窄时沿切线拖动。顶部显示整次手势的累计角，可以越过 180°。
- **Scale**（默认 `R`）拖轴端方块改变局部单轴倍率。拖中心菱形向右或向上等比放大，反向缩小。使用 **Center** 时，缩放和旋转围绕起手时的分支中心。

点网格按钮开关吸附，旁边的数值框设置当前工具的步长。拖动期间查看 Scene 顶部的轴名、累计量和吸附状态。松开后 Inspector 更新，一次 **Undo** 还原。按 `Esc` 或切出窗口取消，之前的 **Redo** 仍可用。

### 对照相机取景

1. 在 Hierarchy 搜索 `t:render.camera`，选中相机。右下角显示当前场景的取景。点 **Show Frustum** 从侧后方看范围，镜头线框上的三角指向画面上方。按 `Home` 恢复观察机位。
2. 默认画幅是游戏使用的 16:9。可切到 4:3、1:1、9:16 检查左右裁切。垂直视角保持不变，画幅只用于预览。
3. 点图钉固定机位，选中其他对象调整摆放。点击预览画面返回该相机。点关闭按钮隐藏预览，在相机属性里点 **Camera Preview** 可重新打开。
4. 在属性栏搜索“camera”可同时查看镜头参数和挂在该对象上的 Lua 脚本。以展示场景为例，`Main Camera` 上的 `CameraFollow.lua` 会在运行时跟随 Fox。静态预览不运行脚本，也不叠加 HUD。进入 **Play** 查看运行效果。

未启用的相机也能预览。游戏使用已启用且有世界变换的相机中编号最小的一台。提示 **Missing world transform** 时可点 **Add World Transform**。垂直视角应大于 0° 且小于 180°，近裁剪面应大于零，远裁剪面应在近裁剪面之外。

### 检查刚体和碰撞范围

在层级中搜索 `t:physics.body`，选中对象，在属性栏搜索“physics”。缺少局部变换时，点 **Add Local Transform** 才能建体。

1. 在 **Rigid body** 中选择静态、动态或运动学。只有动态体显示质量和重力倍率。质量为 0 时，按单位密度和形状体积计算。
2. 选择碰撞形状。自动盒体取建体时各轴世界缩放的绝对值，包含父级缩放。显式盒体填三个半边长，球体填半径，圆柱和胶囊还需填写柱段半高。显式尺寸以米为单位，不再乘缩放。胶囊总高等于柱段高度加两倍半径。切换形状会保留暂时用不到的数值。
3. 勾选 **Overlap only** 后，物体可以穿过触发区。关闭它可调整摩擦和弹性。
4. 修改形状、尺寸或触发器时，视口自动画出当前对象的轮廓。点 **Frame Collider** 查看完整轮廓，绿色表示实体，黄色表示触发器。用视口的 **Collision** 或属性栏的 **Show Collider** 隐藏线框，按 `Home` 恢复观察机位。

**Actual size** 沿形状自己的三个轴测量，悬停可读完整数值。线框显示当前草稿建体时的范围。进入 Play 后线框隐藏，运行中的缩放变化不会自动重建碰撞体。

按住 `Ctrl` 在层级里多选刚体。在 **Search common properties** 搜索 **Friction**，点字段名展开。可以直接改值，或在 **Mixed** 时点 **Use #12** 让所有对象采用 #12 的值。**Reset Field** 将这一项恢复为默认值。手动改盒体的某一轴会保留各自的另两轴。按 `Ctrl+Z` 一次撤销整组操作。

- 看到 **Inactive on #14** 时，按下方提示调整选区。例如自动盒体不能和显式盒体一起改半边长。切换形状时若有一个对象的尺寸无效，全组保持原样。按底栏编号找到该对象，修正参数或移出选区后重试。
- 点 Scene 的取景按钮看清选区。点 **Collision** 同时检查多个碰撞体。改变形状、尺寸或 **Overlap only** 会自动显示轮廓，隐藏的对象仍隐藏。

### 查看原生组件的来源

1. 打开 XGame 的 `components` 场景，选中 **RustSpinner**。属性搜索可输入插件名、描述文件路径、组件名、单位或字段说明。搜“反向”，点 **speed (°/s)** 可以看到负转速的含义。
2. 点击 **behaviors-demo** 所在行打开 **Plugin Details**。可复制描述和动态库的工程相对路径。下方各组件显示声明的默认值、范围和步长。要看对象当前的值，点 **Back to Inspector** 或按 `Esc`，原筛选和展开的字段会保留。
3. 要查同一插件的其他组件，选择 **behaviors.bobber**。点 **Current scene** 中的 **RustBobber #9**，层级会定位到这个对象，属性栏只筛选浮动组件。列表跟随当前场景，未保存的挂载也会显示。

**Project verification** 分两行显示。文件结果取自打开详情或点击 **Verify Again** 时的清单和文件。启动授权按打开工程时登记的所有插件，与本次启动提供的摘要对一起核对。即使文件一致，仍可能缺少授权。点 **Show Details** 可复制宿主报告。核实来源后使用[可信构建提供的授权](#21-一键构建与示例工程)重启。编辑器查看详情时不会加载动态库，也没有授信按钮。

### 调整粒子并重播

1. 在 XGame 的 `showcase` 里选 **Campfire.Smoke** 或 **Torch**，属性栏搜“particle”。点 **Preview**，等粒子出现后点 **Frame**。时间条旁显示当前存活数，**Max particles** 限制同时存在的粒子数。
2. 拖动时间条定位并暂停。**Tick** 前进 1/60 秒。**Restart** 使用当前随机种子从头播放。想对照同一时刻的两组参数，先暂停再修改，预览会从头算到目标帧。悬停时间可查看当前帧和目标帧。
3. 调整寿命或初速的上下限。点色块选颜色，旁边的 **A** 调不透明度，0 表示完全透明。选择点、球体或盒体后按需调整范围。持续时间为 0 时不限时长。
4. 点 **Edit Curves** 或 **Window → Particle Curves**。横轴是单个粒子的寿命比例。单击图内空白处定位，点 **Add Key** 插入当前采样，拖动圆点调整时间和数值。松开鼠标提交，点 **Undo** 撤销本次拖动。按 **Esc** 或切出窗口可取消尚未提交的改动。选 **Radius** 调半径，选 **Opacity** 或色彩通道修改线性颜色。各通道共用关键帧时间。用 **Previous**、**Next** 切换，**Remove Key** 删除整帧。端点仍在属性栏调整。
5. 想手写扩展参数，展开 **Raw configuration**，确认后点 **Apply Config**。每秒发射量、寿命、初速、重力、起始颜色、种子、发射开关和上限以独立字段为准。无法完整读回的配置会保留原文，先修正再用扩展控件。
6. 切换选择后，点底栏 **Particle draft → Return to Emitter** 找回草稿。原值变动后，先撤销变动，或 **Copy Draft** 复制再取消。删除发射器后仍可复制。原文需显式应用后再保存场景。

预览只用所选发射器当前的世界变换。点 **Reset**、改选对象或进入 Play 都会结束预览。随物体移动和脚本触发的爆发效果请在 Play 中检查。

要同时调整多个发射器，在层级搜索 `t:particle.emitter`，按住 `Ctrl` 选 **Torch** 和 **Campfire.Smoke**。在 **Search common properties** 搜索 **Rate per second**，展开后点 **Use #34** 采用烟雾的发射量。单选 **Torch**，用 **Tick** 和时间条核对效果。暂停预览时撤销会在原时刻重算。

上面列出的八个独立字段都可批改。单改寿命或初速的一端会保留另一端。若有对象的区间会颠倒，底栏提示编号，全组不写入。可改用 **Use** 采用完整区间，或 **Reset Field** 重置这一项。调 **A** 保留各自的颜色，选色保留各自的透明度。种子输入按 `Enter` 提交，按 `Esc` 取消并保留选区。

多选后搜索 **Blend mode**，展开可对照各自的混合方式。点 **Use #34** 统一为烟雾的 **Alpha**，用 **Undo** 撤销整组。起止半径、结束颜色、混合方式、形状、球半径、盒半边长、方向、半角、阻力、时长和循环都可这样调整。手改方向或盒半边长只影响改动的轴。切换形状时，已是目标形状的对象保留尺寸，其他对象获得新形状的默认尺寸。

**Inactive** 表示至少有一个对象用不到此项。先统一形状，或给所有对象设置正时长再改循环。方向不能为零。遇到配置错误或未提交的原文草稿，点 **Inspect #** 回到对应对象，核对 **Raw configuration** 后应用或取消，再多选重试。原文和曲线在单选时编辑。

### 制作通关镜头

1. 场景中准备带世界变换的活动相机、另一台相机和粒子发射器。选择承载镜头的对象，打开 **Window → Timeline**，点 **Create Timeline**。第 0 帧使用当前活动相机。选择其他对象会切换时间轴，层级搜索 `t:animation.cutscene` 可找回。
2. 在刻度上单击或拖动定位。松开鼠标后核对 **Frame**，也可直接输入帧号。**Length** 按固定模拟步计，默认 180 帧。在相机下拉框选另一个机位，点 **Add Cut**。已有切换时用 **Replace Cut**。选择发射器后点 **Add Burst**，在选中帧下方修改数量。
3. 点 **Add Event** 并编辑名称。遇到跳过也需要发出的事件勾选 **Fire on Skip**。点圆点选中关键帧。同轨同帧有多个条目时点 **Key** 轮换。用 **Remove Key** 移除所选条目。保留首帧机位。保存场景前可撤销修改。
4. **Replay** 从头重播，**Freeze** 定格，**Skip** 定位末帧。**End Preview** 还原 Scene。预览只显示编辑场景的镜头和粒子，实际奖励、角色和跳过动作在游戏脚本中处理。用[过场脚本](../../Docs/脚本API.md#过场时间轴)在 Play 或独立游戏中开始播放。
5. 机位或发射器缺失时，撤销删除或替换相应条目。运行中发生错误时，先停止 Play 再修正场景。

### 创建 HUD 控件

从 **Hierarchy → New** 或层级树空白处的右键菜单选择 **UI Panel**，在场景根创建面板。选中面板或它的直接子控件后，菜单的 **Inside panel** 显示目标编号。用 **UI Text**、**UI Button** 或 **UI Image** 继续添加内容。选普通对象时在根创建。

画布自动打开并沿用当前预览画幅。没有空位时先调整面板或移动已有控件。图片在 **Image** 字段选资源。按钮用 **Test Input** 验证键盘和点击，游戏行为另挂脚本。每次创建可以单独撤销，保存场景后重开可继续编辑。

### 调整 HUD 布局

1. 在 XGame 的 `showcase` 场景选 **HUD.Title**，点属性栏的 **HUD Canvas**。画布使用游戏相机，顶部可选横屏或竖屏。点 **1:1** 查看所选对象的实际像素，再点一次回到全幅。
2. 点画布里的元素可以改选。拖选框内部移动，拖边或角调整尺寸。拖动时按 `Esc` 取消，松手后按 `Ctrl+Z` 撤销整次拖动。普通场景中的位置和旋转不受影响。
3. 点 **Anchors**，拖动金色圆点可改变相对父框的定位，元素在当前画幅保持原位。按住 `Shift` 拖动重合的锚点，可把右下锚点分离出来。再切换画幅查看拉伸效果。偏移以像素计，可以为负。
4. **Game text** 切换工程预览语言。属性栏只列出该词条实际填写的译文，点击整行也能切换。**Overflow** 表示字形超出扣除边框和内边距后的内容框。**Clipped by parent** 表示祖先限制了可见范围。遇到缺字或错误词条，先检查字体和 `locales.ron`。改完词条表或工程键位后点画布工具栏的刷新按钮。

在 **Text 100%** 选择 100% 至 200% 的游戏字号，检查换行与 **Overflow**。切换画幅、译文或 **Test Input** 会保留倍率。控件尺寸和命中范围保持不变。需要解决溢出时可调整控件、字号或文案。倍率只在本次画布生效，关闭后恢复 100%。

画布使用工程默认按键，预览语言不写入玩家偏好。点 **Back to Scene** 或按 `Esc` 离开画布。

### 测试 HUD 按钮

1. 选 **HUD.Button**，点 **Test Input**。蓝框标出可以点击的部分。出现 **Blocked** 或 **Partly blocked** 时点 **Show** 后的编号检查挡住它的对象。装饰元素可取消 **Interactable**。
2. 在框内按下并松开，查看 **Clicked** 后面的对象编号。按住拖出再松开会取消点击。用 `Tab` 按顺序移动焦点，用方向键选择相邻控件。也可以直接点 **Tab order** 下的整行。金框表示游戏焦点，用回车或空格试按。 选中一行后点 **Earlier** 或 **Later** 调整 Tab 顺序。保存场景后游戏使用新顺序。要恢复自动排序，可撤销这次移动，或把控件的 **Tab index** 改为 0。
3. 点 **Edit Layout** 返回布局。试按不执行脚本。点脚本名查看或更改绑定，缺少组件时可以点 **Add Interaction** 或 **Add Script Component**。这些编辑可以撤销。进入 **Play** 核对脚本效果、运行时布局与试玩按键。玩家改键请在独立游戏的[设置面板](#玩家设置)中验证。

### 编辑与保存

- 第一次保存未命名场景时，在 **Save Scene As** 输入新的 `.json` 绝对路径。已有文件不会被覆盖。退出文本输入后按 `Esc` 或关闭页签，再从 **Window → Save Scene As** 找回输入的路径，之前的退出或切换请求会取消。
- 底栏的 `Unsaved` 表示有未保存改动。撤销或重做回最近一次保存的位置会显示 `No changes`。看到它仍应留意其他窗口可能已经修改了文件。
- 有改动时切场或关窗，核对来源、工程路径、当前场景、增删改的对象数以及环境变更。选 **Save and Open** 或 **Save and Close** 会写入当前场景再继续。选 **Discard and Open** 或 **Discard and Close** 会丢弃场景草稿。**Cancel** 或 `Esc` 返回编辑。放弃草稿不会撤销已写回的预制体资产。Play 中选“Save and Close”会先停止播放，只保存进入 Play 前的编辑。
- 保存冲突时可以取消，排查后重试，或点 **Save a Copy** 保留双方修改。独立场景写到新文件。工程会进入[另存审核](#识别和另存工程)，确认用草稿替代副本中的当前场景时，勾选 **Use my draft in the copy**，再点 **Save and Switch**。来源工程不变。若对方再次编辑，须重新核对。审核时按 `Esc` 返回场景，原选择和目标路径会保留，重开后须重新审核。
- 编辑时也可直接按 `Ctrl+Shift+S` 另存。切换目标损坏时先修复目标，再从当前草稿重试。
- Inspector 由反射 schema 生成：字段边界、默认值、单位、步长、分组、只读标记来自组件声明，与 MCP 的 `engine.describe`、查询和命令计划同源。只读字段（例如动画转场运行态）只能看，不能通过面板写入。
- 编辑写盘走“项目锁 + 原文件备份 + 逐文件替换”的事务；中断后重新进入会先恢复未完成事务。跨文件写入失败（例如场景文件被占用）会回滚已写文件。**取消登记的场景即使文件仍在，也会被作者入口拒绝**——删场景要走编辑器/Agent 的登记流程，不能只在磁盘上删文件。
- 执行原生行为需要显式授权。参数为 `--trust-native-plugin <DLL SHA-256>:<元数据 SHA-256>`，两段都是小写十六进制，缺一不可。缺少授权仍能[查看原生组件的来源](#查看原生组件的来源)，启动播放时会拒绝执行。
- 点字段名或右键选 **Field Details**，在该行下方查看完整值、类型和字段路径。可复制值或路径，再点字段名收起。带局部变换的对象会自动计算世界变换，修改位置请用 `core.transform`。
- 预制体实例的可还原字段会显示来源文件与原值。确认后点 **Revert Field**，一次撤销会连同派生变换一起恢复。来源或草稿有变化时请重新查看。工具栏 **Revert** 会还原整棵实例树。
- 还原某档细节时，在 **Inspector** 搜索 `lod`，点 **max_distance (m)** 或 **model**。核对 **Source LOD** 的模型和距离，换序后可在 **Source field** 查看来源行。点 **Revert Field** 仅还原所选值。还原距离需要两端都有唯一的同名模型，还原模型需要唯一的相同距离。若出现重复或缺项，先修正对应档，再展开字段复查。 遇到 **Model source unavailable** 时，先修正来源预制体里的模型或补齐文件与外链。点字段名收起详情，再点一次重新读取。确认出现正确模型后再还原。
- 多选还原支持基础字段、刚体生效参数、发射器独立字段，以及材质基色、金属度、粗糙度与两个覆盖开关。还原材质数值保留覆盖开关。混入无来源的对象时整组不会写入，先从选区移除对应编号。

### 从实例查找预制体

1. 在 `showcase` 的 Hierarchy 点**Filter**，选**Instances only**。普通的 `Pillar`（#21）会被筛掉。带层叠图标的 `Pillar`（#22）是实例根，右键点 `Top` 选**Select Instance Root**可以回到它。
2. 铅笔表示有覆盖。悬停或右键看来源、覆盖数量及前几项。根上的“Child overrides”表示子项有差异。根的摆放保留在场景中。Play 时不把运行变化标成覆盖。
3. 右键点成员，选**Show Source Asset**。资源浏览器只显示对应的文件，可点**Copy Path**。按 Esc 或点**Back to Assets**回到先前的资源视图。查看来源不会填入放置路径。
4. 警告图标表示来源或对比有问题。悬停查看原因。修复文件后点资源浏览器的 **Refresh** 或再次定位。查看待新增成员和完整的写回范围，请点 **Apply** 打开预览。

### 比较回放和复验故障

1. 用同一版 `xgc-player <project> <steps> --replay <input> <new-folder>` 记录一次固定步回放。给项目之外的新目录命名。需要对照画面时追加 `--capture 3` 等实际步号。
2. 打开 **Play Log → Review Replays** 或 **Window → Replay Review**。在 **Run folder** 粘贴输出目录或其中的 `report.json`。对照另一次运行时再填写 **Reference folder**。点 **Load Run**。文件缺失或摘要不符时保留上次结果，修复文件后重新载入。
3. 点击 **First issue** 查看首个故障及可用的实体、脚本槽和行号。**First difference** 跳到两份模拟记录首次不同的步，**First image change** 跳到同设备首次不同的配对截图。用 **Previous** 和 **Next** 前后对照，悬停可查看完整摘要。没有完成的步不显示模拟值。
4. **Export Case** 在系统临时目录新建 `input.txt` 和 `case.json`。输入截到最早的故障或差异，启动故障保留第一步。**Copy Folder** 复制目录。复验资料不含项目内容，仍需原工程或整包。
5. 停止试玩，保存匹配的源工程。**Run Prefix** 用编辑器旁的同版播放器和全新自动化存档做 CPU 复验。可点 **Stop Replay** 中止。结果不同可将新目录下的 `result` 与原记录对照。整包、启动时未识别的工程和需要原生插件的项目请用独立播放器按原授权条件复验。

### 批改场景对象的材质

1. 停止试玩，解锁 Inspector。在 Hierarchy 中选中带材质的对象，打开 **Window → Material Editor**。多选后也可点 Inspector 的 **Edit Materials**。
2. 选 **Roughness**、**Metallic** 或 **Base Color**，设置统一值。前两项勾选 **Inherit** 时保留存储数值，着色时使用材质资产或模型的值。基色按 RGBA 分量设置，和资源颜色相乘。这里只改场景组件。
3. 点 **Review Changes** 核对场景、版本、对象编号、字段和覆盖开关。相同的项会跳过。关页后从 Window 找回。点 **Cancel Review** 返回调整。改选或场景改变时先取消审阅再重新核对。磁盘冲突时保留草稿，先另存副本或处理外部修改。
4. 点 **Apply to Draft**，整批可用一次 `Ctrl+Z` 撤销。按 `Ctrl+S` 保存场景。要在另一个会话执行，审阅时点 **Copy Commands**，在目标场景中用 [edit_plan](reference.md) 重新检查目标和版本，单独提交。

### 给 Ground 换材质并检查引用

1. [另存 XGame](#识别和另存工程)，打开 `showcase`，在 Hierarchy 选 `Ground`（编号 `#12`）。展开 Inspector 的 `render.material`，点第一行的 **Concrete.mat**。也可以在属性栏搜索 `render.material`。
2. 搜索并点选 **BlueGloss.mat**。在 **Studio** 中，**Shared sphere** 显示共享材质，**Target #12** 显示 Ground 采用该材质后的效果。两者使用同一套默认灯光和项目画质。目标保留主网格的静止形状、朝向、缩放和实体颜色，模型贴图也参与渲染。看下方同一行的共享值和金色 **Entity override**。色块可悬停查看颜色乘数。切到 **Scene A/B** 查看当前场景快照。**Current #12** 为原材质，**Preview #12** 只替换 Ground 的材质。两图使用编辑相机、场景灯光和项目画质，不带选中色。调整机位、显隐或灯光后点 **Capture Again**。材质文件变化时点 **Refresh**。点 **Cancel** 放弃。
3. 点 **Apply Material**。也可以从 **Content Browser** 把 `.mat` 卡片直接拖到属性栏的材质名上。应用后 **Original** 自动开启，选中高亮暂时隐藏，手柄与选择保留。再点一次可恢复高亮。**Clear Reference** 只解除当前实体的绑定。用 `Ctrl+Z`、`Ctrl+Y` 检查变化，再按 `Ctrl+S` 保存场景。
4. 看 **Roughness** 行。Ground 仍使用实体值 0.90。取消勾选 **Override**，这一行改为显示材质值 0.35。再勾选可继续编辑上次的实体值。**Metallic** 独立切换。未勾选时，面板优先显示材质值，其次取模型值，两者都不可用时显示“Unavailable”。
5. 搜索 `roughness` 或 `roughness_override` 都能找到同一行。点字段名看实体保存的数值，右键 **Override** 可复制开关路径或查看开关详情。
6. 在 **Content Browser** 选中材质，点 **References → Materials**。场景行可以点选定位，跨场景时会先确认未保存的修改。预制体行列出来源和实体，悬停查看字段。当前场景以草稿为准，其余登记场景和收录的预制体按磁盘内容统计。

找不到材质时，在窗口点 **Find Broken**，或不选材质直接点 **References → Materials**。选中异常行后点属性栏的 **Broken reference** 重新绑定。外部文件有变动时先点 **Refresh**。检索覆盖已登记目录的全部可见文件。清空检索时会回到新选中的文件，未重新选择则保留原滚动位置。出现 **Partial** 时先检查目录权限再刷新。浏览和取消都不会补写 `.meta`。已有有效元数据的材质按 GUID 绑定，无元数据的材质按项目相对路径绑定。

移动或删除文件前，在 **Content Browser** 右键点文件，选 **Dependencies**。也可选中文件后点 **Window → Dependencies**。左侧 **Used by** 列引用方，右侧 **Uses** 列外部文件，窄栏上下排列。点路径沿依赖继续查看，用 **Back** 和 **Forward** 返回。换选其他文件时点 **Use Selection**。点 **References** 查看支持的组件字段，**Copy Report** 复制当前快照。外部改动或补回缺失文件后点 **Rescan**。动态拼接的 Lua 路径和未覆盖的组件要另行核实。

### 导入模型和材质

停止 Play 后点 **Window → Asset Import**，或在 **Content Browser** 右键模型、材质选 **Asset Import**。新增文件用 **Rescan**。选中 `Resources/Fox.gltf`，点 **Import All** 检查全部模型与材质。再次导入时，**Built** 显示重建数量，**Reused** 显示复用数量。**Inputs** 列出源文件和依赖的内容摘要，悬停查看完整值。

- glTF 2.0 支持单个外部缓冲和 PNG。取消 **Include animations**，点 **Import Selected**，核对 **Clips** 变为 0。GLB 按原文件验证，材质可预览基色、金属度和粗糙度。
- 在工程外输入一个新文件的绝对路径，点 **Export Copy**，模型用 `.glb`，材质用 `.mat`。导出不会覆盖文件或替换场景引用。若提示输入已变，先重新导入。
- **Last good preview** 显示上次成功的结果。修复报错文件后重试。**Clear Cache** 清除产物并保留选项。关页签再打开仍可继续，换工程或退出时释放本次会话的缓存与选项。

### 检查模型动画

1. 在 XGame 的展示场景中选 **Fox**。点 **Window → Animation** 或按 `Ctrl+6`。窗口可以停靠在下方或右侧。选 **Survey**、**Walk** 或 **Run**。拖动预览图旋转模型。
2. 点 **Play Clip** 播放，取消 **Loop** 可停在末端。拖动时间尺定位，用 **Previous Frame**、**Next Frame** 或 **Frame** 数字框按每秒 60 格查看。切换到其他页签会暂停预览。预览不运行游戏脚本。
3. **Dopesheet** 按节点和轨道列出导入文件中的关键帧。用 **Filter tracks** 筛选，点击菱形定位。**Curves** 查看所选通道的分量和插值。形变权重可按目标查看。导入源只读。
4. 有动画事件时点事件名定位，超出当前剪辑的事件不可跳转。配置根运动后可查看起点至游标的局部位移。模型外链损坏时修复源文件，再点 **Reload Model**。

### 绑定剪辑和编辑事件

1. 选择有动画模型的对象，添加或展开 `animation.animator`，点 **Open Animation**。选中剪辑只切换预览。点 **Bind Clip** 才把名称和时长写入组件，并把播放时间归零。绑定可一次撤销。已有状态机驱动时请在状态机里检查剪辑。
2. 移动游标，点 **Add Event**，输入名称和秒数，点 **Apply Event**。从列表选一项后点 **Edit Event** 修改，或用 **Delete Event** 删除。事件属于这个对象的 Animator，在其各段剪辑间共享。确认事件时间没有超出实际播放时长。
3. **Hide** 后从底栏 **Event draft** 找回。若换选，点 **Return to Object**。事件表有冲突时先恢复原表。撤销或重做重建了对象时，核对选中对象后点 **Reconnect Draft**。也可以点 **Cancel Event** 再编辑。保存场景后运行，跨过事件的下一步才会调用游戏脚本的 `on_anim_event`。
4. 运行时，绿色 **Game** 显示对象当前实际播放的剪辑、位置和时长。下方蓝色选中项和播放头只控制本地预览。暂停游戏后可以把两者停在不同帧对照。
5. 还原预制体事件时，在 **Inspector** 搜索 `events`，点 **time (s)** 或 **name**。核对 **Source event**、秒数及来源路径后点 **Revert Field**。还原时间需要两端各有唯一的同名事件，恢复名称需要两端各有唯一的同时刻事件。两端都仅有一条时可逐项恢复。缺项或重复时，先核对原表并修正，再收起并重新展开字段。若有未提交的事件，点 **Resume Event** 返回草稿。
6. 多选时搜索 `events Land` 改同名事件的 **Event time (s)**，或搜 `0.125 name` 改同一时刻的 **Event name**。点字段后用 **Use #** 统一为某个对象的值。若要保留各自的差异，点 **Compare Prefabs**，逐行核对 **Instance** 与 **Source** 后点 **Revert Field**。来源变动后点 **Refresh Sources** 重新核对。缺项或存在多个匹配时，点 **Inspect #** 查看对应对象的事件表。

### 检查动画状态图

1. 选择展示场景的 **Fox**。点 **Window → Animator**，也可以从 `animation.state` 或 `animation.layers` 点 **Open Animator**。**Layers** 切换基础层和有遮罩的附加层，**Parameters** 查看本层数值。
2. 拖动节点整理位置，拖空白处平移。滚轮以指针为中心缩放，**Frame All** 恢复自动排列。排列只影响当前窗口。点连线、编号或 **Edges** 中的行，检查来源、目标、阈值和淡入时间。**Condition met** 表示条件成立，**First match** 表示按当前状态和参数最先命中的项。
3. 运行并暂停。查看当前状态、剪辑和混合比例，切层可对照本层权重和骨骼遮罩。淡出剪辑被多个状态复用时，以片名和比例为准。需要精确采样单个剪辑时打开 **Animation**。

### 检查和调整场景灯光

1. 打开 **Window → Lighting**。方向光和点光合计最多九盏同时入槽。左侧按优先级列出场景里的灯，**Off** 表示强度已关闭，**Over limit** 表示超出槽位。**No range** 的点光仍占槽。右侧 **Shadow slot** 只显示分配结果，画质也会影响阴影。
2. 选择灯，点 **Earlier**、**Later** 或 **Make First** 立即调整顺序。注意原来最后一盏生效的灯可能被挤出。看 Scene 对比效果，按 Ctrl+Z 恢复。
3. 用 **Edit Lighting** 修改环境色、灯名、方向或位置、光色、强度和阴影。点光还可以调半径。也可用 **Add Directional** 或 **Add Point** 新建。**Remove Light** 先标记移除，点 **Keep Light** 撤回标记。
4. **Apply Lighting** 写入场景草稿，保存场景后才落盘。**Cancel Lighting** 放弃这次修改。隐藏后点底栏 **Light draft** 找回。Play 时只读。遇到磁盘冲突可在 **Scene Changes** 比较 **Lighting** 的三个版本，点 **Show Lighting** 查看本地场景。
5. 停止 Play 后也可由 **Scene → View → Lighting** 进入。点 **Check Camera**，选游戏相机或其他相机。查看 512 × 288 的场景原图和去掉所选灯后的结果，不含 HUD。**Highlight Changes** 用黄色标出有变化的像素。拖框测量局部，按 **Previous Light** 或 **Next Light** 保留选区换灯，**Reset Area** 恢复全图。零变化只说明这次取景中没有可见差别。
6. **Capture Again** 在场景变化或修复相机参数后重新取景。灯表有改动时用 **Back to Lights** 返回重选。检查不会切换主相机，也不会让候补灯接管空出的槽位。

### 回看角色运动

选择同时具有 Animator、局部变换和角色控制器的对象。刚体接管运动时改用 Scene 的碰撞检查。在 **Window → Animator** 点 **Motion**，保持选中并运行。暂停后用 **Previous Sample**、**Next Sample** 或滑条查看最近 300 步，点 **Latest** 返回当前步。只有读数随游标变化，场景画面保持在实际暂停步。切换记录对象、切场景或停止会清空旧记录。

- **Script input** 是脚本实际收到的映射轴、动作和按下、松开边沿。
- **Velocity** 是物理结算后、脚本运行前的速度。步末值有变化时另列 **Velocity at end**。对照水平速度、地面法线、胶囊尺寸与状态机参数。要查看当前步的碰撞线框，在 Scene 的 **Gizmos** 中勾选 **Selected Collider**。
- **Emitted** 和 **Lua handled** 分别列出截至所选步最近一次发出的事件和最近一次回调成功的事件。两行可以来自不同事件。游戏暂停期间不会重复报告旧事件。

### 编辑动画状态图

1. 停止播放，选择带 Animator 和动画模型的对象，打开 **Window → Animator**。在 **Layers** 选择基础层或已有的附加层，点 **Edit Graph**。
2. **Add State** 创建状态。点节点或从 **States** 选择状态，输入名称后按 **Rename**。选择剪辑，调整速度和循环，点 **Set Entry** 指定入口。删除前先移走入口并解除相连的转场。
3. 在 **Parameters** 输入参数名，按 **Add Parameter**，设置初值。选起点，点 **Add Edge**，再选来源和目标。来源可以为 **Any State**。点编号或从 **Edges** 选边，设置条件、阈值和淡入时间。零秒使用该层的默认时长。**Earlier** 和 **Later** 调整匹配次序，第一条匹配的转场优先。
4. **Apply Graph** 一次写入本层并从入口重新开始，随后保存场景。**Cancel Graph** 放弃本次草稿。隐藏窗口后从底栏 **Graph draft** 找回。换选后点 **Return to Object**。若属性有冲突，先撤销冲突修改，确认是原对象后再按 **Reconnect Draft**。模型文件损坏时修复文件再试。

### 同时调整多个对象的动画图

1. 解锁 Inspector，在 Hierarchy 按住 `Ctrl` 选中对象。展开 **animation.state** 或 **animation.layers** 中的 **Graph fields**。也可直接在 **Search common properties** 输入 `parameters speed`、`idle walk threshold at least` 或 `upper weight`。
2. 核对层、状态和条件。点 **Mixed** 对照各对象，点 **Use #** 采用该行的值。也可直接调数值、切换循环或点 **Reset Field**。按 `Ctrl+Z` 撤销整组。参数是场景初值，脚本可在第一步覆盖它。转场时长为零时使用该层的默认淡入时间。
3. 若某对象缺项或名称、转场条件有歧义，点 **Inspect #** 在 Animator 检查。先修正名称或条件，或单独编辑该对象，再重新多选。调整层、状态或转场顺序不会改变匹配依据。
4. 遇到状态图草稿，点 **Resume Graph**，换过对象时点 **Return to Object**。应用或取消后再批改。基础层和附加层的草稿各自保护对应组件。
5. 选中预制体成员后，展开 **Speed**、**Threshold** 或 **Weight** 等字段，点 **Compare Prefabs**。即使实例值一样，也能对照各自的来源。悬停在对象编号上可查看两端的完整路径。点 **Revert Field** 还原这一项，其他状态、转场和层保持原顺序。修复缺失或重名项后点 **Refresh Sources**。

### 录制局部变换

1. 在有 `project.xgc` 的工程内，选择带 **Transform** 的对象，添加 `animation.animator`。使用空的模型剪辑名，移除该对象的状态机和根运动配置，或另选一个独立的父对象做位移动画。
2. **Window → Animation → New Transform Clip**。填写 **Clip name** 和 **Length**。点 **Start → Record Key** 记录对象的局部姿态。在 Scene 中移动对象，点 **End → Record Key**。场景中的移动仍是一次普通编辑。
3. 拖动曲线定位，点击圆点吸附到关键帧。**Position / Rotation / Scale** 分别显示位置、四元数和缩放。**Edit Values → Apply Key** 可直接改姿态，**Replace Key** 用对象当前姿态替换。**Delete Key / Undo Key / Redo Key** 只处理剪辑草稿。隐藏后由底栏 **Clip draft** 返回。
4. 点 **Create and Bind** 在工程根创建 `.anim.ron` 文件，再保存场景。重开后点 **Play** 复核。关闭循环可停在最后一个关键帧。**Edit Clip Copy** 必须换新文件名，**Unbind Clip** 或撤销绑定会保留已有文件。若提示文件占用，换名重试。

复用已有剪辑时，在 Inspector 搜索 `transform_clip`，点 **Select Clip** 或从 Content Browser 拖入文件。在 **Resource Picker** 选择轨道，拖曲线或点 **Previous Key**、**Next Key** 核对采样。**Apply Clip** 将引用、播放时间、时长和局部基准一起更新。**Clear Reference** 解除引用并将时间与时长归零，文件仍保留。

多选时展开共有的 **Clip** 字段。任一对象与局部变换剪辑冲突时整组不会写入，可先选择独立的父对象。文件在预览之后改变时点 **Refresh** 重新核对。单选时双击文件名定位到资源目录，点 **Clips** 查看引用。

绑定局部剪辑后，模型动作 `clip` 和根运动 `root_motion` 只读。要改用模型动画，选中对象，在 Inspector 点 **Clear Transform Clip**。这会解除引用并重置时钟，保留剪辑文件。用 **Undo** 恢复。若打开的场景已有冲突，也可先清除变换剪辑再保存。要同时播放两类动画，可把局部剪辑放在有 Transform 的独立父对象上。

### 给 Bouncer 换模型

给已有的空对象加模型时，用 **Add Component** 加入 `render.mesh`。如果字段下方提示 **Mesh hidden**，点 **Add World Transform**。这会根据实体的局部变换和父链补齐渲染与拾取所需的组件，可以单独撤销。换好模型后按 `F` 查看完整范围。

1. [另存 XGame](#识别和另存工程)，在 `showcase` 选中 **17 Bouncer**。在 Inspector 搜索 `render.mesh`，点 **Built-in sphere**。
2. 搜索 **Fox.gltf**，按住左键拖动右侧小图。拖动只转动小图。选 **Walk**，点 **Play clip**，再拖动时间轴停在指定秒数。点 **Rest pose** 返回静止姿态。清空搜索，选 **Box.glb**，点 **Apply Model**。也可以从 **Content Browser** 把工程里的 `.glb` 或 `.gltf` 拖到模型字段上。
3. 按 `F` 聚焦。点击方块边角检查选取，点 **Original** 切换选中高亮。换网格只改外观，碰撞体、动画配置和材质保持原值。用 `Ctrl+Z` 和 `Ctrl+Y` 检查切换，按 `Ctrl+S` 保存。
4. 重开工程，在资源浏览器选 **Box.glb**，点 **References → Models**，点击场景里的 Bouncer 行即可返回模型字段。要恢复球体，请点字段里的 **Box.glb**，选 **Built-in sphere** 并应用。`capsule` 目前也使用球形网格。

小图显示首个图元和基色贴图。**Mesh** 是当前姿态沿 X、Y、Z 的尺寸，实体编号旁的值计入世界朝向和缩放。图会自动取景，用左下标尺判断比例。隐藏窗口暂停，换模型清空预览进度。预览只采样基础剪辑，应用时保留实体的动画设置。要看控制器、叠加层和根运动，请在 **Play** 中检查。

模型列表包含内建图元、工程内容目录和搜索目录里的模型。新绑定优先使用唯一 GUID，无元数据时使用项目相对路径。再次应用同一模型会保留原有的短路径。移动文件后点 **Refresh**，再点 **Find Broken**，定位未收录或缺失的引用。若文件存在但预览报错，核对模型旁的 `.meta` 和 glTF 引用的缓冲、贴图。修复后刷新再选。引用范围与目录上限见[材质操作](#给-ground-换材质并检查引用)。

### 挂载和定位 Lua 脚本

1. 把 `.lua` 文件放进工程的 `Scripts` 目录，外部文件有变化时在 **Content Browser** 点 **Refresh**。选中目标实体，用 **Add Component** 加入 `script.lua`。在 XGame 的 `showcase` 中也可以直接选 **16 Spinner**，在 Inspector 搜索 `script.lua`。
2. 点 **Add Script** 追加一项，或点已有脚本名只替换该项。也可以把资源卡片拖到这两个位置。选择窗口按工程路径搜索，注意区分 `Scripts/Spinner.lua` 和 `Scripts/Components/Spinner.lua`。在右侧或下方核对挂载位置。点 **Expand source** 阅读完整脚本，长行自动折行。语法检查不会执行代码，报错时先修复再刷新。语法通过后仍需在 Play 中验证实际行为。

   新脚本点 **New Lua Script**，填写文件名，输入或粘贴源码。点 **Check Syntax** 只检查语法。点 **Create File** 在工程清单登记的脚本目录（默认 `Scripts`）下新建 `.lua` 文件并预览。文件已存在时换名再试。点 **Back** 后可选择继续编辑或丢弃草稿。撤销挂载不会删除文件。 做游戏内暂停菜单时，按[暂停脚本示例](../../Docs/脚本API.md#游戏内暂停)在游戏脚本里处理打开和返回。

3. 点 **Apply Script**。列表按从上到下的顺序派发，**Up** 和 **Down** 可以调整顺序。垃圾桶和选择窗口的 **Remove Script** 只解除这一项，不删除文件。用 `Ctrl+Z` 撤销、`Ctrl+Y` 重做、`Ctrl+S` 保存。Play 期间先停止播放再编辑。
4. 在资源浏览器选一个脚本，点 **References → Scripts**。`paths[1]` 表示第二个挂载项。**Read-only** 表示仅反查。同一实体多次挂载同一脚本时，每行显示挂载次数和对应下标。点击场景行定位到对应实体和下标，跨场景时先处理未保存的草稿。预制体行显示来源。未选脚本时可直接点 **References → Scripts** 查找异常，定位后点 **Broken reference** 重新绑定。

在 **Find in source** 输入文字，可忽略大小写查找。结果按命中的源码行计数，用 **Previous** 和 **Next** 跳转。输入框中也可按 `Shift+Enter` 或 `Enter`。**Copy source** 复制完整原文。外部修复后点 **Refresh** 重新读取并定位语法错误，点 **Back to preview** 返回原筛选和目标。预览期间文件发生变化会阻止替换，请先刷新并核对新内容。

只统计组件挂载。脚本内容里出现的路径不算挂载。新绑定有有效元数据时使用 GUID，否则使用工程相对路径。已有的搜索目录短路径再次选中同一文件时保持原样。脚本写法见[脚本 API](../../Docs/脚本API.md)。

### 对照距离衰减

在编辑态选中声源，点 **Open Mixer → Distance Preview**。金线标出场景距离，绿点表示当前试听增益。缺少监听者时使用原点。点 **Listen** 播放当前 WAV，拖动曲线或修改 **Test distance**。**At Source** 取距离零，**Use Scene** 恢复场景距离。未勾选 **Spatial audio** 时曲线为水平线。

试听使用当前场景的分组、主增益和声源参数。不会移动实体，也不会运行脚本。文件损坏时修复 WAV 后再点 **Listen**。换选、离开、启动 Play 或点 **Stop Listening** 均停止试听。要核对脚本改变的监听位置，返回 **Back to Buses** 后进入 Play，在选中且正在播放的空间声源旁查看 **Distance**。

### 检查 Play 总线

1. 在 Inspector 选中 `audio.source` 所属实体，点 **Open Mixer**，也可用 **Window → Audio Mixer**。蓝色标出当前声源的路径。**Playing source** 表示这块采样里有该实体的声部。**Source routing** 只说明设置的路径。脚本发声也会计入相应总线。
2. 进入 **Play**。SFX、BGM、Voice 是组输出，Direct 是直送主输出的信号。Master 是游戏最终混音，Monitor 是送往编辑器预览的信号。每个读数对应标明步号的同一块样本。电平条显示 −60 到 0 dBFS，白线是均方根，悬停可看数值。**No samples** 表示没有当前读数，**Silent** 表示实际样本全为零。Game 工具栏静音和设备状态仍会影响能否听见。
3. **Solo** 独听一条，**Mute** 将该条从监听移除，**Reset Monitor** 恢复。编辑器暂停时用 **Step** 取得下一块。切回 Scene、隐藏或关闭本页、切场和停止均恢复原混音。监听操作不改场景、脚本或玩家音量。
4. 游戏脚本可启用[暂停混音和按钮提示音](../../Docs/脚本API.md#游戏内暂停)。**Game paused** 指游戏内暂停。**Scene gain** 对照当前音频块首尾的场景增益，**UI voices** 统计这块里的界面声部数。编辑器工具栏的暂停会停止步进，需要 **Step** 才会取下一块。

### 试听和替换音频

1. 把 PCM16 或 Float32 的 `.wav` 放入工程的音频目录。示例工程可用 `Resources/Audio`，新建工程可用 `Resources`。文件刚复制进来时，展开 **Content Browser** 点 **Refresh**。
2. 在展示场景选 **16 Spinner**，在属性栏搜索 `audio`。**Volume** 用 0 到 1 的线性值，旁边显示对应分贝，0 显示静音。**Pitch & speed** 可调 0.05 到 16 倍，1 倍为原速。点 **Preview Source** 听当前文件的音量、速率和循环效果。修改参数后再点一次试听。
3. 点 **Beep.wav** 打开选择器。新实体先用 **Add Component** 加入 `audio.source`，再点 **Select Audio**。按路径筛选文件，在波形上单击设起点或双向拖选。**In** 和 **Out** 可按秒输入，结束点不含在选段内。**Cursor** 显示源文件位置，**Range** 显示所选时长。点 **Full clip** 恢复整段。点 **Play Original** 原速播放选段一次，再点 **Preview settings** 用当前实体的设置试听同一选段。两种模式互相切换，均跳过总线和距离衰减。波形按窗口高度放大，dBFS 显示源文件峰值。调整区间、换文件、刷新或隐藏选择器会停止播放。选段仅用于试听，应用仍绑定完整文件。没有输出设备时仍可绑定有效文件。
4. 点 **Apply Audio**，或从资源浏览器把 WAV 拖到文件按钮上。这里只改 `clip`。新建声源默认不自动播放，需要随场景启动时请勾选 **Play on start**。按 `Ctrl+Z` 和 `Ctrl+Y` 检查撤销与重做，按 `Ctrl+S` 保存。
5. **Bus** 默认选 `sfx`（音效），也可选 `bgm`（音乐）、`voice`（对白）或 `master`（直接送到主输出）。所有声音都受主音量控制。要检查总线和距离对增益的影响，进入 **Play**。有 `audio.gain` 的实体在当前场景完成首帧后显示只读增益。这个值是模拟计算结果，不能用来判断设备是否正在输出声音。
6. 在资源浏览器选中 WAV 后点 **References → Audio**。这里仅提供原音试听。场景行可定位到实体和字段，预制体行显示来源。点 **Find Broken** 检查缺失或未收录的引用，定位后点 **Broken reference** 选择替换文件。

**换掉 Spinner 的剪辑后，Beep.wav 仍可能需要随包交付。** 用 **Audio source** 查看已绑定字段，再查看 **Lua literals** 下的 `Scripts/Jumper.lua`。跳跃脚本用自己的路径播放声音，替换或清除实体字段不会改写脚本。用[脚本引用](#挂载和定位-lua-脚本)定位挂载者。此处只列已挂载脚本中的 WAV 相对路径字面量，不能推断动态拼接的路径或证明某个分支会执行。即使列表为空，移除文件前也应检查包内资源和实际运行结果。

### 查看 Play 诊断

如果 **Step** 已经把状态栏换成帧号，点底栏 **Play Log** 找回之前的错误。底栏红色数字统计当前场景尚未恢复的脚本来源以及日志中的其他错误。同一槽位的同一回调反复失败只计一次。**Recovered** 显示恢复步，历史仍可搜索。面板最多保留 256 条记录。试玩中点 **Clear** 保留每个未恢复脚本来源的最近一条错误。**Stop** 后仍可查看，再点 **Clear** 全部清空。再次点 **Play** 或切换工程会开始新记录。

1. 搜索场景名、`#16`、脚本路径、GUID、步号或报错内容。步 0 表示进入播放，之后按固定步从 1 计数。重载显示刚完成的步号。**Collapse** 显示匹配项的最近一步和次数，取消勾选可逐条看。**All sources** 区分脚本、资源、插件与运行时。**Errors** 和 **Info** 按来源与搜索条件统计折叠前的记录，含已恢复的历史。点击只看该类，再点取消。点事件类型或摘要查看 **Event details**，拖选文字，或点 **Copy Record** 复制整条记录。点 **Back to Log** 返回。
2. 双击场景和步号或点 **Find Entity** 选中当前场景里的对象。双击脚本路径或点 **View Source**，在日志右侧显示打开时的磁盘文件，按记录行号高亮。拖分隔线调整宽度，点 **Close Source** 收起。**Disk differs** 表示打开或上次刷新时读到的文件与记录不同，**Recorded** 保留原行节选。点 **Refresh** 重读。**Copy Location** 复制绝对路径，有行号时附行号和第 1 列，指向行首。批回调没有单一责任实体。另一关的记录可以在停止后点 **Open Scene**，有草稿时先决定是否保存。
   点 **Set Editor** 或 **Preferences → External Tools**，输入可信编辑器的绝对路径，在 Windows 上选择 `.exe`。按程序支持的参数格式选择 **Arguments**，点 **Save Editor**。回到日志点 **Edit Script**。若文件又变了，核对后刷新重试。原行消失时用 **Open File** 只打开文件。清空路径并保存可停用。
3. 首次挂载或运行报错时，连续播放会暂停。修复首次挂载错误后按 **Step** 重试。已挂载的脚本重载失败时原代码继续生效。保存修复后的文件，等下一次轮询，选中 **Info** 查看 **Reloaded**。逐实体脚本保留 `state` 和生命周期进度，已执行的 `start` 不会重跑。普通 Lua 局部变量会随新代码重新初始化。
   **Running previous script** 显示最近一次仍沿用旧脚本的挂载。**Active** 是执行版本，**Attempt** 是本次未通过的版本，读取失败时显示 **unavailable**。两者显示内容摘要的前八位。用 `paths[0]` 这样的原始下标或摘要搜索，批回调显示 **Batch**。悬停消息查看完整摘要和当时报错行的节选。
4. 进入场景时发现模型、材质或音频路径缺失，或挂载的脚本找不到时，先 **Stop**，再在登记场景点 **Fix Reference**。应用前核对实体和字段，绑定后可撤销。原引用已改动时该入口会消失。运行时动态拼出的路径仍需单独验证。
5. 原生插件拒载时，在 **Play Log** 按插件名或声明路径检索。点 **Plugin Trust → Files** 查看完整路径和声明摘要。多项声明可按序号切换。**Verify Again** 只重新核对文件，原拒载记录仍保留。**Imports** 显示库文件的普通直接导入名，延迟、间接和运行时依赖需另查。**Copy Report** 复制诊断，**Back to Log** 保留筛选。按 **Steps** 独立核实来源后通过[可信启动入口](#21-一键构建与示例工程)重启。

停止后会回到进入 Play 前的选择、草稿和撤销历史。外部保存的脚本文件会留在磁盘上。

### 写回预制体

1. 先保存场景，选中实例内任一成员，点 **Apply** 打开 **Prefab Review**。窗口可停靠、放大或隐藏。用 **Window → Prefab Review** 找回。关闭会丢弃预览，点 **Preview Selection** 按当前选择重新读取。
2. 核对来源路径和成员编号，展开组件查看字段。**Before** 和 **After** 对照改值。**Ignored** 中的根摆放和外部父级留在场景中，仅有这类变化时不能提交。
3. **Shared instances** 列出实例根、所在场景、已保存和草稿状态。独立场景只统计本文件。变体可能覆盖基底的值。已有实例不会自动同步字段，需要时用 **Revert** 读取来源。新增成员时核对拟分配编号。移除成员时核对会解除关联的场景实体，这些实体仍保留在磁盘上。
   - 变体的 **Event bindings** 列出每项动画事件覆盖的来源成员及定位键。改时间看事件名，改名看秒数，两列都改时核对整行。**Replace entire event list** 表示变体会固定事件表，后续不再继承基底的事件变动。要恢复继承，把事件表改回基底内容，再次预览并写回。
   - **Graph bindings** 列出变体动画图的来源成员和绑定。例子中 `machine.states["Idle"].speed` 表示变体只改 Idle 的速度，基底移动 Idle 后仍能继承其他状态。转场要核对起点、终点、比较方式和参数。看到 **Replace entire list** 时检查旁边的路径，只有该表停止继承。将表改回与基底相同并写回可恢复继承。
   - **LOD bindings** 显示变体各档的定位依据和写入结果。例如把立方体的切换距离改为 3.25 米时，核对 **Model** 后的模型名。给 24 米一档换模型时，核对 **Distance** 后的距离。两列都改会同时核对原模型和原距离。**Replace entire LOD list** 会固定整张表，取消可保留草稿。
   - **Variant blocked** 后显示无法解析的依赖文件。检查事件名称和时刻、状态或层重名、缺少的条件参数、动画层驱动类型以及 LOD 的重复或缺失模型和距离。用 **Undo** 撤销有问题的编辑，修正后点 **Preview Selection** 重新核对。冲突解除前无法确认。
4. 点 **Cancel** 或在普通停靠状态下按 `Esc` 保留草稿。点 **Apply Changes** 才更新来源。若出现外部修改提示，先保留自己的修改，再重新打开并预览。
5. 要保留场景改动，另按 `Ctrl+S`。撤销不能恢复写过的资产或场景文件。新增成员时撤销可还原草稿中的绑定，移除成员时撤销不会恢复已失效的来源。自动化操作见[写回与撤销范围](reference.md#将实例写回预制体资产)。

---

## 6. 独立游戏与播放器（`xgc-player`）

运行独立游戏请使用 `xgc-player`。要做无头整包回放，也可以使用 `xgc run-cooked`。`xgc play` 只用于 WAV 试听。

```powershell
# 双击或运行发布启动器即可游玩
& '.\dist\XGC\Play-XGame.cmd'

# 在已准备的源码项目上跑 300 步，使用清单中的逻辑场景名
$trust = (Get-Content -Raw -LiteralPath 'xgc\target\release\xgame-plugin-trust.txt').Trim()
.\xgc\target\debug\xgc-player.exe projects\XGame 300 --scene scenes/components.json --trust-native-plugin $trust

# 回放三关演练的输入记录，需先生成三关工程和对应输入文件
.\xgc\target\debug\xgc-player.exe tmp\xgc-m2-course 37255 `
  --replay tmp\xgc-m2-course\input.txt tmp\xgc-m2-replay `
  --capture 1222,11795,12308,22595,23808,37255
```

- 位置参数：`<cooked 目录 | 项目目录 | project.xgc> [帧数] [--scene <场景名>]`。
- 启动前在 PowerShell 设置 `$env:XGC_THREADS = '8'`，可为该终端随后启动的播放器启用并行。可选 1 到 64，默认 1。大场景的绘制准备使用指定大小的线程池，模拟调度器在值大于 1 时允许无冲突且支持分区的系统同时执行。该值不限制整个进程的线程总数。用 `Remove-Item Env:XGC_THREADS` 恢复默认。详见[独立复测](../bench/README.md#只测-xgc-并行)。
- `--replay <输入> <新输出目录>` 只能指定一次，`--capture <步号,...>` 必须和 `--replay` 一起用；`--scene` 不能为空。可在[回放记录](../acceptance/m2-course/README.md#回放画幅与指针)中指定游戏画幅、语言和点击坐标。
- 播放器只读项目与游戏包。[游戏设置](#玩家设置)与存档分别保存在当前用户目录。
- 原生行为在打包后同样需要 `--trust-native-plugin`；`xgc run-cooked` 也接受同一授权参数。授权是“本次启动的显式授权”，不是把项目标记成永久可信，也不是插件签名证书。

---

### 用户数据与存档

在 Windows 资源管理器输入 `%LOCALAPPDATA%\XGC`，按启动方式进入子目录，再找工程清单中 `game_id` 对应的文件夹。槽位位于其中的 `Saves/<slot>.sav`。例如正式游戏的 `checkpoint` 在 `%LOCALAPPDATA%\XGC\Player\<game_id>\Saves\checkpoint.sav`。

| 启动方式 | 子目录 | 用途 |
|---|---|---|
| 播放器窗口或直接指定帧数 | `Player` | 原生工程与同款发布包共享进度 |
| 编辑器 Play 或单步 | `Preview` | 开发者反复试关 |
| CLI 模拟、Agent 模拟、播放器回放 | `Automation` | 与手动游玩隔离的测试进度 |

搬迁和重新发布同款游戏时保留 `game_id`。新建或另存独立工程会分配新身份。直接复制目录会保留身份，同一 Windows 用户下的两份副本仍共享进度。没有工程清单的独立世界按来源路径分区，移动后不保证续读。在其他系统上优先用绝对路径 `XDG_DATA_HOME`，否则用 `$HOME/.local/share`。用户目录不可用时，检查播放器错误输出或 Play 诊断。

窗口游玩时，画面上方会在写入成功后短暂显示“进度已保存”。如果写盘失败，游戏会暂停。检查可用空间、用户目录写入权限以及是否有其他程序占用存档，再点 **重试保存**。重试写入失败当时的进度，即使画面已经切到通关场景也不会重跑关卡。**不保存，继续游戏** 会放弃本次写入。下一次存档成功前退出，会丢失尚未保存的进度。编辑器 Play 的错误见 [Play 诊断](#查看-play-诊断)。

如果写入失败的提示还在，点窗口关闭按钮或按 `Alt+F4` 会要求确认。选 **保存并退出** 后，写入成功才会关窗。再次失败时可以处理存储问题后重试。**取消退出** 会回到原提示，保留待保存的进度。**不保存，退出游戏** 会放弃本次进度，下次只能从上次成功保存的位置继续。没有待处理的写入失败时，关窗仍会直接退出。

### 制作工程输入表

1. 在 **Window → Project Settings → Edit Settings → Input** 点 **New Map**，或检查现有映射后点 **Edit Copy**。
2. 输入名字，点 **Add Action** 或 **Add Axis**。选择要修改的动作或轴向。选 **Keyboard**、**Mouse** 或 **Gamepad**，选择按键后点 **Add Binding**。键盘支持 Ctrl、Alt 和 Shift 组合。连续轴可选 **Analog**。
   用 **Always** 下拉框选择生效范围。**Gameplay** 用于游玩，**Paused Menu** 用于脚本通过 `set_game_paused` 暂停后的菜单，**Always** 在两种状态下都有效。轴的两个方向共用范围。编辑器的 **Pause** 与 **Step** 不改变这个选择。
3. **Shared with** 标出在同一状态下该输入还会触发的动作或轴向。要解除冲突，点对应行 **Remove** 后重新指定。也可以保留有意共用的按键。
4. 在 **New file name** 填新文件名，不含文件夹。点 **Create Map File** 在工程根目录创建 RON。已存在的文件不会被覆盖。用 **Save Project Settings** 切换工程引用，**Cancel** 保留新文件和原工程引用。重开工程并进入 Play 检查。
5. 还没创建文件时，**Discard Map** 可放弃此次映射编辑。原文件已被其他程序改动时，先核对改动，用 **Keep Draft as New Map** 保留当前编辑内容，或丢弃草稿后重新加载源文件。

### 手柄输入

在 **Window → Project Settings → Input** 点 **Controller Monitor**，无需编辑工程。连接手柄后，金色圆环显示原始摇杆位置，蓝点显示经过圆形死区处理的输出。下表列出六根轴的整数采样、死区和结果。切换 **Gameplay** 和 **Paused Menu** 查看相应范围内手柄对工程动作和轴的贡献。这里不读取玩家改键，也不切换游戏状态。外部更新映射后点 **Reload Map**。用 **Stop Monitor** 结束。

在工程的 `input.ron` 里可以为同一个动作保留键鼠和手柄绑定。用 **Project Settings → Input → Check Bindings** 查看结果。以下示例用空格或手柄下方的面键跳跃，用 A、D 或左摇杆左右移动。

```ron
InputMap(
    actions: {"Jump": [Key(Space), Pad(South)]},
    axes: {"MoveX": (positive: [Key(KeyD), Analog(LeftX)], negative: [Key(KeyA)])},
)
```

- [Pad 按钮和 Analog 轴名称](../crates/xgc-sim/src/input/pad.rs)区分大小写。动作只接受离散输入。连续轴写入正向列表时保留符号，写入负向列表时反向。数字键优先，两端一起按时归零。摇杆向上、向右为正。
- Windows 下聚焦 **Game** 或独立游戏窗口。当前自动选择首台可用的 XInput 手柄，方向键可导航游戏 HUD，下方面键可确认。重获焦点或换手柄后先松开按键并让摇杆回中。游戏内暂停与继续时也要释放持续输入。
- 无头或实窗[回放](../acceptance/m2-course/README.md#回放手柄输入)只采用记录中的设备。脚本也可直接[查询手柄](../../Docs/脚本API.md#45-输入)。

### 触摸输入

在 **Game** 或独立游戏画面内触摸。第一根手指可点按游戏 UI 和拖动，其他手指通过[脚本输入](../../Docs/脚本API.md#45-输入)读取。第一根手指离开后，先抬起所有手指再开始下一次点击。移出可见游戏画面会取消这次点击。点按设置菜单时可直接切页或拖动音量条。自动化可用[双指回放](../acceptance/m2-course/README.md#回放触摸输入)。

### 玩家设置

在独立游戏和播放器中按 **Esc** 暂停并打开设置。项目占用 Esc 时用 **Shift+Esc**。用鼠标操作，或按 Tab 和方向键移动焦点，按 Enter 或空格确认。音量条获得焦点后可用左右键微调。选择语言会立即预览面板文字，点 **保存** 才会应用到游戏。点 **取消** 放弃本次修改。没有存档也可以设置。

玩家设置从游戏内打开。编辑器的 **Preferences** 管理创作工具，**Project Settings** 管理工程默认值。编辑器的 **Play**、**Pause**、**Step** 和 **Stop** 只控制试玩。

- **语言** 默认简体中文。用各语言的自称切换。脚本可通过 [`current_language(ctx)`](../../Docs/脚本API.md#417-场景切换) 获取已保存的选择。写死在场景或脚本里的文字不会自动翻译。
- **总音量** 默认 100%，在游戏混音之后统一调节，调至 0% 静音。
- **画质** 默认沿用项目配置。低、中、高档会覆盖项目的单项画质设置，选回默认即可恢复。编辑器停止 Play 后恢复编辑视口的项目画质。
- **键盘绑定** 在项目有动作或轴时显示。点击键名后按新键，可按住 Ctrl、Alt、Shift 的任意组合再按主键，Esc 取消本次按键录入。轴的正负方向分别设置。橙色提示标明生效范围重叠且共用按键的动作与轴向，包括备用键。单键 D 也会匹配 Ctrl+Shift+D，两个修饰键组合不同时则分别匹配。在播放器中用滚轮或翻页按钮查看更多绑定。按映射顺序替换第一个键盘绑定，保留备用键、鼠标、手柄和模拟轴。自定义动作显示工程里的名称。直接查询物理键的脚本不受改键影响。
- **手柄** 在项目未使用 Start 时用它打开设置，也可用 Esc。用方向键移动焦点、A 确认、B 返回。选中要修改的按钮，松开所有按键并让摇杆回中，再按一个新按钮。录入时 B 也可以绑定，按 Esc 取消录入。断开手柄或窗口失焦会取消录入。橙色标出共用按钮的行。每行只替换第一个手柄按钮，保留键盘、鼠标、备用按钮和模拟轴。**Revert** 恢复该行，**Reset controller** 恢复所有手柄按钮，点 **Save** 生效。

在 **Keyboard** 页点 **Revert** 还原该行的主键，点 **Reset keys** 还原全部主键。**General → Reset all** 同时重置语言、音量、画质和键位。以上操作均需保存。设置保存在[相应用途和游戏身份的目录](#用户数据与存档)下的 `settings.json`，与 `Saves` 平级。试玩使用独立的预览数据，编辑器不写玩家设置，自动化和回放使用默认设置。文件损坏时会提示并按默认值运行，可先备份原文件，再打开面板重新保存。保存失败时本次修改仍在面板里，可修复写权限后重试。重置设置不影响关卡进度。

### 六语界面

在工程根目录创建 UTF-8 的 [`locales.ron`](../../projects/XGame/locales.ron)。不需要词条的工程可省略。示例游戏使用 `zh-CN`、`zh-TW`、`en`、`ja`、`ko`、`ru` 六个语言代码。每个词条可按需提供其中一种或多种，已有译文的占位符集合须相同，顺序可不同。缺少玩家所选语言时先找 `en`，再按上述顺序取第一份可用译文。直接输入的普通文字不受语言代码限制。

1. 在场景或预制体的 `ui.element` 文本中填写 `loc://hud.title`。普通文字原样显示。
2. 需要计数时，在译文里写 `{n}`，通过 [Lua](../../Docs/脚本API.md#415-游戏-ui) 传 `loc://hud.count?n=42`。多参数用 `&` 分隔，例如 `?n=2&total=5`。词条 ID 和参数名可用字母、数字、点、下划线和短横线。每个参数只传一次，值不能为空或包含 `&`，按原文插入，不做 URL 解码或二次替换。
3. 操作提示在译文里写 `{key:Interact}`。轴的正、负方向分别写 `{key:MoveX+}`、`{key:MoveX-}`。名称按工程的输入映射填写，引用中无需传键名。优先显示第一个键盘绑定的完整键名，没有键盘绑定时显示首项。保存[玩家设置](#玩家设置)即可更新已有提示和计数的语言。
4. 运行 `xgc check <工程目录>`。修复空词条、占位符、输入名称、静态引用和缺字后，重新打包并[复验界面](../acceptance/README.md#六语界面)。Lua 动态拼出的错误引用会原样显示，需实际触发对应分支检查。

**判断字形能否随包带走。** 窗口菜单和关卡文字在本机字体缺字时共用内嵌的 XGC UI Fallback。它覆盖引擎设置及两个示例的当前词条。新项目添加文字后，关注体检结果中的两类提示。

- `[text.system_font]` 表示该字依赖本机字体。导出仍可继续，编辑器会显示数量和首例。命令行按码点列出第一次出现的词条和语言。交付前在目标机逐一复验，或按[字库维护步骤](../acceptance/README.md#六语界面)扩充字库并重建工具。
- `[text.glyph]` 表示当前运行环境也无法绘制该字。先解决缺字，再导出。两类检查覆盖词条表中的原文。动态参数、按键名称和脚本直接写入的文字还要在游戏中查看。

### 升级工程与重建游戏包

关闭编辑器并备份工程。已有第 4 版工程须一次性将 `project.xgc` 的 `format_version` 改为 `5`，添加必填字段 `game_id`（带双引号的 32 位小写十六进制字符串，行尾保留逗号）。XGame 使用[模板](../../projects/XGame/project.xgc.in)中的原值，保留已有场景、实体水位和插件摘要。其他游戏可用 PowerShell 的 `[guid]::NewGuid().ToString('N')` 生成一次，随工程保存。先体检，再从源码重建到新目录。旧包与对应播放器成套保留。

旧工程或安装目录下的测试档不会被扫描、迁移或删除。若确需保留，先核对来源游戏和槽位，退出游戏后单独备份，再将确认匹配的文件复制到相应用途的空槽位。勿将测试档覆盖到正式进度。

## 7. CLI 与 MCP 使用

### 7.1 常用 CLI 流程

以下示例使用 §2.1 准备好的源码工程。选择新的输出目录，整项目打包将收录原生插件。资产型 `cook` 与单世界打包不适用于含原生插件的 XGame。

```powershell
$cli = '.\xgc\target\debug\xgc.exe'
$trust = (Get-Content -Raw -LiteralPath 'xgc\target\release\xgame-plugin-trust.txt').Trim()
& $cli check projects\XGame
if ($LASTEXITCODE -ne 0) { throw '项目检查失败' }
& $cli pack projects\XGame tmp\xgc-xgame-package
if ($LASTEXITCODE -ne 0) { throw '项目打包失败' }
& $cli run-cooked tmp\xgc-xgame-package 300 --scene scenes/components.json --trust-native-plugin $trust
```

完整子命令、参数和退出码见[参考手册](reference.md) §2。

### 7.2 MCP（`xgc mcp`）

```powershell
# stdio JSON-RPC 服务；一行一个 JSON 消息
$trust = (Get-Content -Raw -LiteralPath 'xgc\target\release\xgame-plugin-trust.txt').Trim()
.\xgc\target\debug\xgc.exe mcp --project projects\XGame --trust-native-plugin $trust
```

发送两条消息即可看到工具面（`params` 省略或传 `{}` 均可）：

```json
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}
{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}
```

- `initialize` 的响应里 `serverInfo.name = "xgc"`、`serverInfo.version = "0.1.0"`（本轮实测）；协议标识 `xgc.agent/1` 出现在初始化结果的 `instructions` 中。协议版本协商支持 `2024-11-05` / `2025-03-26` / `2025-06-18`：客户端请求其中之一就原样回显，否则用 `2024-11-05`。
- 工具名和参数以 `tools/list` 为准，示例与对应的 JSON-RPC 方法见 [reference.md](reference.md) §3。
- 工具名规则：JSON-RPC 方法里的 `.` 换成 `_`（`world.get` → `world_get`）；`tools/call` 的 `name` 用下划线名，`arguments` 用方法输入 schema。所有工具调用都包在 `tools/call` 里，成功结果为 `isError: false` 的文本内容（JSON 字符串或“列/行/紧凑”文本），工具业务拒绝为 `isError: true`，而不是 JSON-RPC 错误。
- 本地 stdio 服务不监听网络、没有认证；能启动进程并由客户端的 `--project` 指定项目就是信任边界。带原生插件的项目做预览/运行类调用（如 `sim.run`）时同样需要 `--trust-native-plugin`；`edit.*`/读类工具不会因文件摘要匹配就获得执行 DLL 的权限。
- 启动时指定 `--project` 只绑定清单与原生组件目录。典型顺序为 `world.load`→ `world.query` / `world.get` → `edit.plan` → `edit.apply` → 需要时 `edit.revert` / `edit.undo` → `world.save`。无头回放用 `sim.run {record:true}` 拿 `trace_id`，再用 `sim.replay` 复跑。另一个方法 `engine.replay` 会重放编辑事务并替换当前世界。工具契约与字段见 [reference.md](reference.md) §3。

---

## 8. 项目目录与格式版本

发布副本只需运行时文件。源码项目另有 §2.1 的模板与发布文件清单。

```text
dist/XGC/projects/XGame/
├── project.xgc                 # 项目清单，格式版本 5
├── scenes/                     # 世界文件，格式版本 7（JSON 包络）
│   ├── showcase.json
│   ├── character.json
│   ├── components.json
│   └── sandbox.json
├── Prefabs/Pillar.prefab.json  # 预制体，格式版本 9（+ .meta）
├── Scripts/*.lua               # Lua 脚本（+ .meta）
├── Resources/                  # 模型 / 纹理 / 音频（+ .meta）
├── Plugins/                    # 原生行为：behaviors.json + behaviors.dll
├── input.ron                   # 输入映射
└── .xgc-project.lock           # 写入协调锁（体检/播放只读，可不存在）
```

清单的 `scene_catalog.entry_scene` 指定唯一入口。`build_order` 记录从零开始计数的关卡顺序，未配置关卡时使用空数组。`files` 逐项登记场景名与世界文件。XGame 直接使用 `scenes/*.json` 作为场景名。保持逻辑名、场景登记及输入引用一致，详见[文件格式](reference.md#41-版本表)。

## 9. 示例、验收演练与打包

### 9.1 现成参考

- [原生行为插件](../examples/behaviors-plugin/README.md)演示本机 DLL 的授权和固定步姿态核验。
- [远岸接力](../acceptance/m2-course/README.md)提供三关项目、固定输入和回放比对方法。
- [LanternHarbor](../acceptance/m6-real/README.md)演示整包签发、独立接收、增量更新和回滚。

### 9.2 验收演练的最小命令集

使用 §2.1 生成的交付目录，检查发布副本和整包。完整回放同时覆盖无头编辑器、播放器与 CLI，搬迁后会核对项目、插件摘要及终态。仅对本次在本机构建的可信目录执行。

```powershell
.\dist\XGC\xgc.exe check .\dist\XGC\projects\XGame
if ($LASTEXITCODE) { throw '发布副本检查失败' }
powershell -NoProfile -ExecutionPolicy Bypass -File tools/test-release.ps1 -Release dist/XGC
if ($LASTEXITCODE) { throw '搬迁回放失败' }
```

图像回归还需实机核对适配器、驱动、字体和参考图，见[验收说明](../acceptance/README.md)。

### 9.3 测试

```powershell
# 全工作区（建议串行；CI 的 CPU 测试可以并行）
$env:RUST_TEST_THREADS = "1"
cargo test --manifest-path xgc/Cargo.toml --workspace --all-targets --locked --offline -j 1

# 单 crate / 单测试
cargo test --manifest-path xgc/Cargo.toml --locked --offline -p xgc-cli --test native_project_check
cargo test --manifest-path xgc/Cargo.toml --locked --offline -p xgc-agent --test mcp

# 仓库门禁（从仓库根执行）
powershell -File tools/check-docs.ps1 -Enforce
powershell -File tools/check-no-compat.ps1 -Enforce
cargo run --manifest-path xgc/Cargo.toml --locked --offline -p xgc-xtask -- check
```

自动检查范围以 [CI 工作流](../../.github/workflows/xgc.yml)为准。

### 9.4 打包与发布

- `xgc cook <项目根> <输出目录>` 复制运行时资产并写入 `cook.json`，单独资产包没有入口场景。XGame 的插件需要整项目 `pack`。
- `xgc pack <项目目录或 project.xgc> <输出目录>` 生成可运行包，包含二进制世界、依赖资产、脚本、输入、清单与声明的原生插件。无原生插件时还可使用 `xgc pack <世界.json> <项目根> <输出目录>`。
- [包清单](reference.md#包清单摘要)的摘要覆盖场景目录、ID 水位、输入、渲染、碰撞与文件表。构建或打包只读插件文件。运行时用 `--trust-native-plugin` 提供本次可信构建的 DLL 与原始描述文件摘要对。
- 发布前保存可回退版本的播放器、完整包和签名。若换包进程中断，按 §9.7 恢复。不要手动覆盖或删掉事务目录。

### 导出 Windows 独立游戏

1. 停止 Play 并保存当前场景。点右上角 **Export Game** 打开 **Build Profiles**。核对来源目录，点 **Build order** 查看完整顺序。**Dependencies** 显示全部登记的场景文件、输入映射和原生插件。**Template icon** 表示沿用程序模板图标。**Open Scene List** 可修改工程入口和顺序。先保存或取消场景列表、工程设置中的草稿。
2. 点 **Edit Profile** 编辑下表中的应用名、版本、目录名、图标、启动场景、画质和诊断。**Save Profile** 将配置保存到工程根目录，之后可在编辑器和命令行复用。**Startup override** 标出本次构建实际使用的入口，工程入口保持不变。隐藏后可点底栏 **Build draft** 找回。另一窗口已改配置时，先记下自己的修改，再点 **Cancel → Reload** 核对磁盘值。
3. 点 **Check Project** 做只读体检，核对场景、脚本、资源和问题数。展开 **Resolved references** 查看体检过的场景与预制体引用，点一行查看字段对应的文件路径与原始引用。缺失项可直接复制引用。模型、材质、音频和脚本挂载可点 **Locate Field** 定位到 Inspector，预制体内的引用可点 **Locate Source** 查看来源文件。跨关时可取消并保留原草稿。若提示引用变化，请重新体检。**Copy Log** 复制命令行日志。点 **Profile** 返回。输出目录默认在工程旁，从工具包打开的发布副本默认导出到与工具包同级的 Games 文件夹内。可以用完整路径覆盖一次，成功后自动恢复默认位置。请选择新位置或本游戏先前的完好导出目录。
4. 导出会执行已保存的游戏代码，请先确认来源。原生插件须在启动编辑器时已获得明确授权。点 **Export** 调用同目录的 `xgc.exe` 和 `xgc-game.exe`，生成未签名的 64 位程序。可切到其他页签再回来查看体检、打包、试启动与发布的进度。遇到 **Failed at** 时按标明的阶段查看错误，修复后重新导出。调试时要一起构建 `xgc-cli`、`xgc-editor`、`xgc-player` 三个包。
5. 看到 **Launch verified** 后，点 **Copy Path** 复制可执行文件位置。更新已有成品时可勾选 **Changes only** 核对本次新增、改变和移除的文件。`.xgpak/` 后的路径表示包内条目，计算安装大小时只计程序与资源包。**Package** 和 **Previous** 标识游戏内容包，单改程序版本时两者可相同。若导出失败，查看日志，修正后重试。
6. 同时复制**游戏名.exe** 和 **游戏名.xgpak**，放在同一个文件夹，双击程序即可启动。保留原文件名，更新时一起替换。游戏按身份读取[存档和偏好](#用户数据与存档)。旧版散装目录请留作备份，另选空闲位置重新导出。

#### 配置与命令行

可在工程根放置 UTF-8 的 [`export.windows.json`](../../projects/XGame/export.windows.json)。所有字段可省略。另存工程会复制这份配置，独立工程有新的游戏身份，导出前请确认应用名和输出位置。

| 字段 | 用途与默认值 |
|---|---|
| `name`、`version` | 文件名和窗口标题默认取工程名，不含路径或 `.exe`。版本默认 `1.0.0`，三段数字各为 0 至 65535，写入 Windows 文件版本。 |
| `platform`、`icon` | 目标为 `windows-x86_64`。可选图标使用工程相对路径和正斜线，指向 256×256 的 RGBA8 静态 PNG，最大 4 MiB。 |
| `scene`、`quality` | 默认沿用工程入口和画质。可指定已登记场景和 `Low`、`Medium`、`High` 之一。保留工程所有登记场景与构建顺序。玩家保存的画质优先。 |
| `diagnostics`、`output` | 默认关闭诊断。启用后或使用通用播放器时，按 F3 切换场景路径和帧统计。项目绑定 F3 时优先触发游戏操作。输出可设为单个文件夹名。面板或命令行显式填写的位置优先。 |

在工具包目录中执行。对含插件的工程，逐个传入独立核实的 `--trust-native-plugin <DLL摘要:描述摘要>`，示例见该工具包的 `README.txt`。下例使用不含插件的自建工程。

```powershell
& .\xgc.exe export-game D:\Games\Harbor D:\Builds\Harbor
if ($LASTEXITCODE) { throw '导出失败' }
& .\xgc.exe export-game D:\Games\Harbor D:\Builds\Harbor-Signed --publisher-key D:\SigningKeys\publisher.pk8
```

私钥保存在工程、输出和仓库外。接收方用独立取得的公钥执行 `xgc verify-package .\XGame.xgpak --publisher $public`，同目录需要配套程序。签名覆盖运行清单及登记的资源内容。程序、版本和许可的来源仍需通过独立渠道核实。启动器拒绝错配、损坏或缺少所需签名的包。

导出先体检、组包，再用成品的 `--verify` 在隔离目录运行入口两步。旧版会保留在同级 `.xgc-game-previous-目录名`，下一次切换会轮换。已有目录身份不同、混入额外文件或内容被修改时，换一个新目录导出。不要把进度、密钥或其他资料放入这些目录。

**交付前复查。** 把项目素材和插件的许可说明写进工程根的 UTF-8 `PROJECT-LICENSES.txt`。导出会将其与运行依赖、[内置字库许可](../crates/xgc-render/fonts/OFL.txt)一起写入资源包。可在 PowerShell 运行 `& .\XGame.exe --licenses | Out-Host` 查看。一键构建的 Windows 模板和示例插件静态链接 VC 运行库。额外插件可能需要其他 DLL，请逐项核对依赖和许可。请另做[搬迁和玩家实窗验收](../acceptance/README.md#独立游戏导出)及目标机通关测试。

### 9.5 发布者签名

发布时先在受限目录中生成一次密钥。私钥是未加密的 [Ed25519 PKCS#8 v2 DER](https://docs.rs/ring/0.17.14/ring/signature/struct.Ed25519KeyPair.html)。私钥目录只允许签发账户访问，Windows 下文件继承目录权限。请将私钥保存在项目、包和版本库之外。下例假定工具已加入 PATH，密钥目录和签名目录已存在。

```powershell
xgc publisher-keygen D:\SigningKeys\publisher.pk8
xgc pack .\xgc\acceptance\real-project\LanternHarbor-xgc .\release\package
xgc sign-package .\release\package D:\SigningKeys\publisher.pk8 .\release\harbor.sig
```

生成和签发成功均返回 `publisher=` 加 64 位十六进制公钥。两条命令都拒绝覆盖已有文件。将公钥通过独立可信渠道固定在启动配置中，分发包目录和同级签名文件。更新时使用新签名文件名。回滚时恢复对应的冻结包与签名，保留原先信任的公钥。

接收端将下例的 `$public` 设为已经核对过的公钥值，省略 `publisher=` 前缀。无需私钥。可用 `verify-package` 检查资产包或可运行包。游戏启动时仍需显式传入同一组选项。

```powershell
xgc verify-package .\package --publisher $public .\harbor.sig
xgc run-cooked .\package 60 --publisher $public .\harbor.sig
xgc-player .\package --publisher $public .\harbor.sig
```

指定 `--publisher` 后，缺少包清单、签名不符或任何登记文件损坏都会阻止启动。窗口、无头和回放使用同一次验签的清单与入口场景。未指定时，包仍做原有内容校验，不验证发布者。原生插件始终另需 `--trust-native-plugin`。签名允许重用已签发的冻结版本，版本选择由发布系统控制。[签名内容与文件格式](reference.md#包清单摘要)。

### 9.6 跨机器增量烹饪

接收机已有完整的 `v1` 包时，把其中的 `cook.json` 单独交给构建机。构建机只需要这份基包清单和新版源项目。为增量选择一个源目录之外、尚不存在的输出目录。

```powershell
xgc pack .\xgc\acceptance\real-project\LanternHarbor-xgc .\delta --delta-from .\inbox\cook.json
```

资产包用 `xgc cook <项目根> <增量目录> --delta-from <基包清单>`，单世界用 `xgc pack <世界.json> <项目根> <增量目录> --delta-from <基包清单>`。基包和目标须同为资产包或同为可运行包。构建机仍解析依赖、计算文件摘要并回读生成的世界。只有接收机缺少的内容才写入增量目录。只改运行配置时可以没有 `blobs` 目录。

将整个增量目录复制到接收机。下例的 `v2.sig` 由发布端按[发布者签名](#95-发布者签名)对同一版本的**完整目标包**签发，`$public` 由接收机独立固定。增量本身不能启动。

```powershell
xgc apply-delta .\v1 .\delta .\v2 --publisher $public .\v2.sig
xgc run-cooked .\v2 60 --publisher $public .\v2.sig
```

另存到 `v2` 可保留 `v1` 供回滚。也可把输出指定为同一个 `v1` 目录进行原地更新，事先另存冻结包和签名。两种方式都需要暂存完整目标包的空间。基包不匹配、文件损坏或验签失败时不发布新版。未指定 `--publisher` 时只校验内容，跳过发布者身份验证。详见[增量格式](reference.md#增量传输目录)和[双端复验](../acceptance/m6-real/README.md#跨构建机增量复验)。

### 9.7 发布中断后离线恢复

若 `cook`、`pack` 或 `apply-delta` 在换包时被终止，暂停其他发布任务，保留输出目录和所有同级隐藏项。即使源项目和增量文件已经移走，也能对**原来的正式输出路径**执行恢复。不要传入 previous 或暂存路径。

例如原地从 v1 升到 v2 时，若正式目录消失或仍带空标记 `.xgc-pack-transaction`，使用已保存的 v1 签名。

```powershell
xgc recover-package .\live --publisher $public .\v1.sig
if ($LASTEXITCODE -ne 0) { throw '恢复失败，请保留现场' }
xgc run-cooked .\live 60 --publisher $public .\v1.sig
```

若新版已在正式目录就位且旁边还留有带标记的旧包，两条命令都改用 `v2.sig`。恢复命令会保留新版、回收旧包。若正式目录独自存在且无标记，命令只复核包，重复执行安全。签名必须对应留下的版本。未签名项目可省略 `--publisher`，此时只校验内容。

恢复成功后仍需保留独立的冻结包和签名，供业务回滚。校验失败时先保存两侧原件，按[恢复判据](reference.md#发布事务恢复)排查。不要手工补标记或把私有暂存目录当成正式包。

---

## 10. 项目维护

**编辑与只读运行。** 编辑器和 Agent 在写入前取得 `.xgc-project.lock`，核对清单、场景和资产原文。取消登记的场景不能从未刷新的草稿写回。项目检查与播放不会补写资源标识。编辑器 Play 与独立播放器都通过 [ScriptedRunner](../crates/xgc-host/src/lib.rs) 调度，比较两端结果时还需对齐输入、帧数和执行授权。

**资源身份。** 资产路径受 `content` 和 `search_paths` 约束。移动资产时一并移动 `.meta` 以保留 `guid://` 身份，再运行 `xgc check`。解析顺序见[参考手册](reference.md) §4.3。

**原生执行授权。** 一个 DLL 可能与多个不同的组件描述搭配。授权要同时核对这两份文件的摘要。仅信任自己已核对过的构建，不从待验证的项目或包中推导授权。

## 11. 常见错误与排查

| 现象 / 错误 | 退出码 | 原因与处理 |
|---|---|---|
| `xgc check` 报 `problems=N`、`check: 未通过` | 2 | 按问题代码修复引用和不安全路径。运行前确认场景已登记。 |
| 顶层 `xgc --help` 找不到 `mcp`/`cook`/`pack` 等 | 2（help 本身） | 顶层 usage 只列部分命令。用源码/参考表里的命令；help 退出码 2 是既定行为。 |
| `--trust-native-plugin` 报错“需要打开项目或登记场景” / 摘要必须是小写十六进制 | 1 或 2 | 该参数必须与 `--project`/项目/世界一起用；哈希为 64 位小写十六进制，格式 `<DLL SHA-256>:<描述 SHA-256>`。 |
| 播放器/编辑器启动后原生组件不生效或报授权失败 | 1 | 检查插件哈希是否与项目清单 `native_plugins` 一致；打包后检查包内清单；没有授权时引擎不会偷偷加载 DLL。 |
| `gate` 图像差异突然升高 | 1 | 核对 GPU、驱动、字体和参考图来源。检查 `trace.txt` 中的帧号从 0 连续，确认参考目录非空。 |
| 打包失败/上次输出被保留 | 1 或 2 | 完整性/授权失败是 1，参数/场景/步数错误是 2；旧输出保留是设计行为。检查包内文件表与哈希，不要手工删除被标记的 previous 目录。 |
| 脚本编译/语法错误 | 2 | `xgc script-check <脚本.lua>` 用与运行时相同的编译器检查；`check` 也会去重编译被引用的脚本。 |
| 测试卡死或 GPU 相关失败 | — | 先设 `RUST_TEST_THREADS=1` 重跑；确认没有别的 GPU 进程/测试并行占设备；跨机器截图差异不能当回归。 |
| 文档门禁或反兼容门禁失败 | 1 | 从仓库根重跑 `tools/check-docs.ps1 -Enforce` / `tools/check-no-compat.ps1 -Enforce`；后者基线只许降，新增命中必须解释或删除。 |

MCP 侧的错误语义不同：JSON-RPC 层错误（`-32700` 解析、`-32601` 方法不存在、`-32602` 缺少或未知工具名）与工具结果里的 `isError: true` 要分开看；详见 [reference.md](reference.md) §3。

---

## 12. 验收范围

- 结构性 Apply 每次可新增一个叶节点或挂载一棵完整实例树。变体只写本层，冲突处理见[资产写回](reference.md#将实例写回预制体资产)。
- 构建、固定步回放、实窗显示和性能预算分别验证。参见[验收说明](../acceptance/README.md)与[优先级](../../Docs/差距分析.md)。
