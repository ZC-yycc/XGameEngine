# XGC 运行流程

> **体裁为流程参考。** 本文描述当前工作区的项目、运行与发布路径。使用步骤见 [README](README.md)，模块索引见 [xgc/AGENTS.md](xgc/AGENTS.md)。

## 项目和插件

1. `tools/build-release.ps1` 调用 Cargo，分别构建 [XGC 工作区](xgc/Cargo.toml) 和[原生行为库](xgc/examples/behaviors-plugin/Cargo.toml)。项目源码没有独立的 Rust 引擎依赖。
2. `-PrepareProject` 在源码项目生成原生清单和插件文件。默认构建在暂存目录准备发布副本。两者共用 [release.ps1](tools/release.ps1)，把库和描述的 SHA-256 写进清单。宿主只读已生成的清单。
3. 项目在 `scene_catalog` 中按构建顺序登记关卡。XGame 的关卡名与文件名一致，例如 `scenes/components.json`。实体身份由文件内的 ID 和项目下一可用 ID 决定。
4. 组件描述供编辑和体检使用。加载原生代码时，宿主还要求调用者提供 DLL 和描述两个摘要，逐项核对后才可执行。

## 从固定步到呈现

- [xgc-store](xgc/crates/xgc-store/src) 读写项目与场景，[xgc-world](xgc/crates/xgc-world/src) 保存实体、组件和反射数据。
- 编辑器 Play、播放器和无头回放共用 [xgc-host](xgc/crates/xgc-host/src) 的 `ScriptedRunner`。固定步执行计划可从 `xgc plan` 检查。脚本、原生组件和物理都通过宿主进入调度，帧末统一处理存读档和切关。
- 实时游戏用 [帧末快照](xgc/crates/xgc-host/src/save.rs)和[会话写线程](xgc/crates/xgc-host/src/save/writer.rs)。先捕获保存请求，再读档和切场。普通步可以和写盘重叠，查槽、读档、切换用户目录与退出等待相关写入结束。最多保留两份快照。保存失败时由播放器暂停并保留未写入的快照供重试。单步和回放返回时已完成写入结算。
- 开放世界宿主可在步间将 [`WorldPoint`](xgc/crates/xgc-world/src/coordinates.rs) 所在单元交给 `ScriptedRunner::rebase`。下一步输入、射线及相机用新邻域坐标。每个视图按上次使用的原点重投影，方向光阴影按世界光空间吸附。存档记录原点，分区档要求宿主已为目标场景登记同一目录。坐标切换本身不会改变驻留集合。
- [场景流送中心](xgc/crates/xgc-host/src/cells/catalog.rs)在第一个固定步前读取目录和初始邻域。移动进入单元外侧四分之一时后台预取。读取线程验证原文并应用源区休眠记录。活物迁移和外区迁入留到固定步提交。新增单元全部就绪后，播放器在本帧绘制结束时提交[邻区材质提示](xgc/crates/xgc-player/src/view.rs)。贴图解码不阻塞分区提交。实际绘制先核对原文并使用命中的像素，再更新提示。当前步模拟结束后、捕获存档前，若中心跨界则等待完整邻域并交换，随后才能开始下一步。只读档或只切关时由目标状态决定邻域。没有中心组件的 Rust 宿主也能用 [`open_cells`](xgc/crates/xgc-host/src/cells.rs) 登记文件，自己请求和提交。成功时一次换原点、移除旧行、接收新列、刷新碰撞查询和音频、粒子坐标，再推进脚本与模拟。切换场景撤销旧请求。直接使用 `CellStream` 时，整世界替换成功后须重新建立目录与调度器。提交时按源身份记录删除、变换、刚体运动和脚本存档变量。跨单元的根带上子节点。分区存档还记录目录摘要和驻留坐标，读档时回收旧预取，从建局时的资产来源核对涉及的原文和父链，重建成功后一次替换邻域。见[分区进度](xgc/docs/modules/模拟与物理.md#分区进度)。
- 启动宿主把清单的 `game_id` 与运行用途交给[用户目录解析器](xgc/crates/xgc-store/src/user_data.rs)。查槽与[帧末存读](xgc/crates/xgc-host/src/save.rs)共用该目录。读档先验槽，再按需切场并应用状态。恢复所有局部变换后在当步按父链刷新世界位姿，供下一次绘制使用。失败写入错误输出和 Play 诊断。
- 首个游戏步前，[宿主](xgc/crates/xgc-host/src/preferences.rs)按用途读设置，传递脚本语言、混音增益、输入映射和画质。独立游戏在[游戏内设置](xgc/crates/xgc-host/src/window/settings.rs)打开时暂停，保存成功才应用草稿。编辑器只向 Game 视图传递试玩输入，执行播放控制，不持有或提交玩家菜单草稿。窗口回放在构造世界前选定自动化用途。
- [界面绘制](xgc/crates/xgc-render/src/renderer/ui.rs)时，[词条表](xgc/crates/xgc-asset/src/localization.rs)按宿主当前语言、键位和引用参数解析 `loc://`。场景与存档只保留原始文本。CLI 截图使用默认语言与工程键位。
- [原生窗口](xgc/crates/xgc-player/src/window/display.rs)通过 winit 接收事件，按客户区物理尺寸配置交换链。取得可绘制的帧后，固定步消费键鼠输入，游戏相机、后处理、HUD 和按需显示的[玩家菜单](xgc/crates/xgc-player/src/window/menu.rs)依次绘制，最后提交显示。实窗回放在提交前读取指定步的画面。
- [渲染器](xgc/crates/xgc-render/src) 负责可见性、模型预取、阴影与图形通道。无头逻辑回放检查状态哈希，窗口呈现与像素对照另有[验收入口](xgc/acceptance/README.md)。

## 构建和发布

独立导出时，[编辑器面板](xgc/crates/xgc-editor/src/app/export_game.rs)调用同目录的 [`xgc export-game`](xgc/crates/xgc-cli/src/export_game.rs)。按保存的工程体检并在暂存区组包。[封装器](xgc/crates/xgc-asset/src/cook/game/archive.rs)生成索引，启动模板写入版本、图标、索引和清单摘要、可选公钥和显式授权。封装器再写入程序摘要、索引和资源原文。[独立程序](xgc/crates/xgc-player/src/bin/xgc-game.rs)只打开自身旁边同名的 `.xgpak`。[宿主](xgc/crates/xgc-host/src/cooked.rs)复用验包时的句柄读取资源和切换场景。启动复验通过后，[发布事务](xgc/crates/xgc-asset/src/cook/game.rs)复查新旧两组文件并切换目录。

双击入口运行 [构建脚本](tools/build-release.ps1)，分开编译编辑器和播放器以隔离编辑器窗口特性，完成原生项目体检、整包生成、可选签发和切换前回放。只有验证成功才替换 `dist/XGC`。工具包内含编辑用项目副本、开发用运行包、编辑器、播放器、CLI 和明确授权的启动脚本。随后对该副本执行独立导出，另行切换 `dist/Games/XGame-Windows`。若此步失败，工具包已更新，保留上次玩家版。构建失败、旧目录归属不明或回放不一致时不可把暂存目录当作交付物。

[产品构建工作流](.github/workflows/ci.yml) 使用桌面同一入口，另测搬迁回放及源码项目初始化。[XGC 工作流](.github/workflows/xgc.yml) 负责代码检查、回归、性能对照和隔离回滚。[隔离回滚](xgc/acceptance/m6-real/README.md#原生签名包隔离回滚)在两个独立签发的原生包之间演练。
