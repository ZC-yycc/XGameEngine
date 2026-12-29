# XGC 阶段状态

> **体裁为状态台账。** 优先级见[差距分析](Docs/差距分析.md)，验收依据见[割接记录](xgc/CUTOVER.md)，使用说明见[根目录指南](README.md)。

## 整体路线图

### 2026-12-28 原生工作区

- [x] [XGC 一键构建、源码项目准备与 Windows 交付](README.md)
- [x] [XGame 四个原生场景与两个原生行为](xgc/examples/behaviors-plugin/README.md)
- [x] [移除旧工作区、转换工具、过期插件入口及构建时的历史检出依赖](Docs/决策记录.md#产品切换)
- [x] [原生项目与整包回放](xgc/acceptance/m6-samples/README.md)
- [x] [两个签名包的隔离发布、增量更新、进程中断与回滚](xgc/acceptance/m6-real/README.md)

### 首款可交付游戏

- [x] [场景首帧、父子变换、拾取与手柄一致性](xgc/crates/xgc-editor/src/app/first_frame_tests.rs)
- [x] [按模型和子树范围聚焦](xgc/acceptance/m3-mouse/README.md#模型和子树聚焦)
- [x] [场景保存点、切场与关窗确认、文件冲突保护](xgc/docs/modules/编辑器.md#保存与离开场景)
- [x] [工程来源、所在目录与独立另存](xgc/docs/modules/编辑器.md#独立工程回归)
- [x] [空目录建工程、导入、最近工程与重定位](xgc/docs/user-guide.md#从空文件夹创建工程)
- [x] [收集关模板、路线编辑和跨进程试玩](xgc/acceptance/m3-mouse/README.md#从空目录制作收集关)
- [x] [新工程键位登记、Play 改键与组包校验](xgc/acceptance/m3-mouse/README.md#从空目录到两个场景)
- [x] [场景登记、显式入口与构建顺序](xgc/acceptance/m3-mouse/README.md#从空目录到两个场景)
- [x] [材质选择、拖放、预览与引用定位](xgc/acceptance/m3-mouse/README.md#材质绑定与引用定位)
- [x] [模型选择、几何预览、引用定位与换模后拾取](xgc/acceptance/m3-mouse/README.md#模型绑定与几何复验)
- [x] [Lua 脚本挂载、排序、源码预览与逐项反查](xgc/acceptance/m3-mouse/README.md#脚本挂载与切场)
- [x] [音频绑定、试听和引用追踪](xgc/acceptance/m3-mouse/README.md#音频绑定与独立试听)
- [x] [Play 错误定位、修复与热重载](xgc/acceptance/m3-mouse/README.md#play-诊断与热重载)
- [x] [游戏身份、正式与预览槽位隔离、只读安装续玩](xgc/acceptance/README.md#存档与续玩)
- [x] [写盘失败保留旧档、暂停游戏与跨场景重试](xgc/acceptance/dawnline/README.md#保存失败与重试)
- [x] [未写入进度的关窗确认、取消和保存后退出](xgc/acceptance/dawnline/README.md#存档失败时关窗)
- [x] [语言、音量、键位和画质按用户保存，回放与预览分区](xgc/acceptance/README.md#玩家设置)
- [x] [六语、字形与界面操作](xgc/acceptance/README.md#六语界面)
- [x] [内嵌六语回退字库与系统字体依赖提示](xgc/docs/user-guide.md#六语界面)
- [x] [Windows 独立导出、启动复验与旧版保护](xgc/acceptance/README.md#独立游戏导出)
- [x] [从空目录制作破晓航线、实窗续玩通关与独立导出](xgc/acceptance/dawnline/README.md)
- [x] [破晓航线 ZIP 解压回放与启动前逐文件核对](xgc/acceptance/dawnline/README.md#核对交接包)
- [ ] [其他开发者独立制作与干净 Windows 双账户交接](xgc/acceptance/dawnline/README.md#目标机交接)

### 编辑器面板

- [x] [56 张基线截图逐图评审与可视化工具盘点](Docs/差距分析.md#逐图评审)
- [x] [属性栏添加组件、分类搜索、重复保护与单步撤销](xgc/acceptance/m3-mouse/README.md#添加组件)
- [x] [Inspector 锁定、编辑和运行目标隔离、移除父级保持姿态](xgc/acceptance/m3-mouse/README.md#属性目标锁定)
- [x] [Inspector 共有字段、混合值对照、基础字段重置和连续拖动撤销](xgc/acceptance/m3-mouse/README.md#共有字段与重置)
- [x] [Inspector 双击文件定位、同名资源消歧与返回](xgc/acceptance/m3-mouse/README.md#双击引用定位)
- [x] [Occlusion 双机位视锥剔除、组索引与实例定位](xgc/acceptance/m3-mouse/README.md#视锥剔除检查)
- [x] [属性折叠、列宽、字段详情与预制体单字段还原](xgc/acceptance/m3-mouse/README.md#字段详情与还原)
- [x] [材质有效值、来源和独立覆盖](xgc/acceptance/m3-mouse/README.md#材质参数覆盖)
- [x] [层级搜索、编号、父级跳转与返回](xgc/acceptance/m3-mouse/README.md#层级搜索与返回)
- [x] [普通对象与预制体的分支删除、取消和撤销](xgc/acceptance/m3-mouse/README.md#分支删除)
- [x] [层级多选、整组改父级、拖回场景根与撤销](xgc/acceptance/m3-mouse/README.md#多选与改父级)
- [x] [场景根、行内改名和未提交名称的找回](xgc/acceptance/m3-mouse/README.md#场景根和行内改名)
- [x] [Scene 临时显隐与拾取锁、双视口粒子和属性预览隔离](xgc/acceptance/m3-mouse/README.md#场景显隐与拾取锁)
- [x] [层级中的预制体根、覆盖和来源定位](xgc/acceptance/m3-mouse/README.md#预制体实例与来源)
- [x] [层级空白处新建、粘贴与添加模型](xgc/acceptance/m3-mouse/README.md#层级空白处创建)
- [x] [音源参数试听与运行时增益](xgc/acceptance/m3-mouse/README.md#音频绑定与独立试听)
- [x] [相机画中画、视锥与画幅切换](xgc/acceptance/m3-mouse/README.md#相机画中画与视锥)
- [x] [刚体类型、形状参数与碰撞范围聚焦](xgc/acceptance/m3-mouse/README.md#刚体与碰撞范围)
- [x] [原生组件字段、插件来源、启动授权与当前场景定位](xgc/acceptance/m3-mouse/README.md#插件来源与启动授权)
- [x] [粒子参数、固定种子重播与独立预览](xgc/acceptance/m3-mouse/README.md#粒子编辑与独立预览)
- [x] [HUD 画布、锚点与示例译文排版](xgc/acceptance/m3-mouse/README.md#hud-画布与六语排版)
- [x] [编辑器英语首选项、多语言内容与 HUD 按钮命中、焦点顺序及脚本绑定](xgc/acceptance/m3-mouse/README.md#编辑器语言与按钮交互)
- [x] [Unity 窗口逐项对照与 UE 暗色视觉约定](Docs/差距分析.md#unity-窗口与-ue-视觉)
- [x] [底部和右侧停靠、偏好、工程清单查看、场景列表、Windows 构建与日志并排详情](xgc/acceptance/m3-mouse/README.md#工作窗口)
- [x] [Scene 与 Game 同屏、游戏画幅、输入焦点、暂停单步与停止恢复](xgc/acceptance/m3-mouse/README.md#scene-与-game)
- [x] [调试布局、个人布局保存、重启恢复和重置](xgc/acceptance/m3-mouse/README.md#个人布局)
- [x] [个人吸附步长、导航灵敏度、场景快捷键与默认值恢复](xgc/acceptance/m3-mouse/README.md#场景工具偏好)
- [x] [工程名、画面与质量设置写入、冲突保护和整包画面对照](xgc/acceptance/m3-mouse/README.md#工程设置)
- [x] [输入映射选取与预览、物理层、内容目录和搜索顺序编辑与整包回读](xgc/acceptance/m3-mouse/README.md#工程设置)
- [x] [Windows 构建配置复用、体检、启动复验、产物差异和旧包保护](xgc/acceptance/m3-mouse/README.md#windows-构建配置)
- [x] [设置、场景列表和构建页签重排、跨区移动、最大化与四列布局](xgc/acceptance/m3-mouse/README.md#个人布局)
- [x] [Hierarchy、Inspector、Content Browser 和 Play Log 独立停靠、找回和重启复位](xgc/acceptance/m3-mouse/README.md#个人布局)
- [ ] [专用分区移动与放大、Scene 工具、Gizmos 和 Stats 工作窗口](Docs/差距分析.md#unity-窗口与-ue-视觉)
- [x] [Content Browser 目录、收藏、多类型检索、同名消歧与模型材质缩略图](xgc/acceptance/m3-mouse/README.md#资源目录与缩略图)
- [x] [预制体卡片与 Scene 拖放、落点预览、取消和换源保护](xgc/acceptance/m3-mouse/README.md#从资源放置预制体)
- [x] [Resource Picker 停靠与找回、绑定目标校验和模型名称草稿保护](xgc/acceptance/m3-mouse/README.md#资源选择工作窗口)
- [x] [材质球与目标网格受光对照、覆盖来源及刷新恢复](xgc/acceptance/m3-mouse/README.md#材质受光对照)
- [x] [模型尺寸、标尺、剪辑预览与拾取复验](xgc/acceptance/m3-mouse/README.md#模型比例与剪辑)
- [x] [脚本只读全文、长行查找、错误定位和刷新](xgc/acceptance/m3-mouse/README.md#展开脚本源码)
- [x] [波形时间刻度、区间试听和设备播放头](xgc/acceptance/m3-mouse/README.md#音频区间试听)
- [x] [资源反查、预制体来源链、脚本槽位核对与返回](xgc/acceptance/m3-mouse/README.md#资源引用分组与返回)
- [x] [预制体写回窗口、共享实例和依赖变体核对](xgc/acceptance/m3-apply/README.md#写回预览与确认)
- [ ] [精确放置、工程与交付交互](Docs/差距分析.md#资源与预制体)
- [ ] [布局、运行预览与诊断恢复](Docs/差距分析.md#运行与诊断)
- [ ] [资源依赖、内容创作、运行分析与回放工具](Docs/差距分析.md#尚缺的可视化工具)

### 验收状态

- [x] [M1 Agent 执行与回放](xgc/acceptance/m1/README.md)
- [x] [M2 三关项目与固定步验收工具](xgc/acceptance/m2-course/README.md)
- [x] [M3 预制体写回](xgc/acceptance/m3-apply/README.md)与[实窗编辑](xgc/acceptance/m3-mouse/README.md)
- [x] [M4 脚本绑定](Docs/脚本API.md)与[装载失败回滚](xgc/acceptance/m4-scene-failure/README.md)
- [x] [M5 同机微基准](xgc/bench/README.md)与[六场景联合验收工具](xgc/acceptance/README.md#六场景中档联合验收)
- [ ] [M3 显示延迟、M5 同批与发布档验收](xgc/CUTOVER.md#仍开放的割接条件)
- [ ] [M1 历史材料与第二台物理机复验，暂缓](Docs/差距分析.md)

早期阶段详见 [2026-12-28 首次切换时的原始台账](https://github.com/ZC-yycc/XGameEngine/blob/5999f028b578facf2f90500ec2324182918f0021/ROADMAP.md)。
