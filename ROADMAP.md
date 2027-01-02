# XGC 阶段状态

> **体裁为状态台账。** 优先级见[差距分析](Docs/差距分析.md)，验收方法见[验收入口](xgc/acceptance/README.md)，使用说明见[根目录指南](README.md)。

## 整体路线图

**当前任务**　[Core](#核心优化-goal) · [Editor](#编辑器-ui-框架重构)　｜　**已有能力**　[游戏交付](#首款可交付游戏) · [编辑器面板](#编辑器面板)　｜　[验收状态](#验收状态)

### 2026-12-28 原生工作区

- [x] [XGC 一键构建、源码项目准备与 Windows 交付](README.md)
- [x] [XGame 四个原生场景与两个原生行为](xgc/examples/behaviors-plugin/README.md)
- [x] [移除旧工作区、转换工具、过期插件入口及构建时的历史检出依赖](Docs/决策记录.md#产品切换)
- [x] [原生项目与整包回放](xgc/acceptance/m6-samples/README.md)
- [x] [两个签名包的隔离发布、增量更新、进程中断与回滚](xgc/acceptance/m6-real/README.md)

### 首款可交付游戏

- [x] [场景首帧、父子变换、拾取与手柄一致性](xgc/crates/xgc-editor/src/scene_view/first_frame.rs)
- [x] [按模型和子树范围聚焦](xgc/acceptance/m3-mouse/README.md#模型和子树聚焦)
- [x] [场景保存点、切场和退出变更摘要、冲突另存与首次保存窗口](xgc/docs/modules/编辑器.md#保存与离开场景)
- [x] [工程来源、另存清单、可用空间与副本复核](xgc/docs/modules/编辑器.md#独立工程回归)
- [x] [Project Manager 停靠、目录选择、创建预检与导入](xgc/docs/user-guide.md#从空文件夹创建工程)
- [x] [最近工程检索、固定、来源与重定位](xgc/docs/user-guide.md#打开与重新定位工程)
- [x] [模板相机预览、试玩快捷键、收集关路线编辑和跨进程试玩](xgc/acceptance/m3-mouse/README.md#从空目录制作收集关)
- [x] [新工程键位登记、Play 验证工程键位与组包校验](xgc/acceptance/m3-mouse/README.md#从空目录到两个场景)
- [x] [场景登记、显式入口、入包状态与构建顺序拖动](xgc/acceptance/m3-mouse/README.md#从空目录到两个场景)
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
- [x] [原生玩家窗口、交换链呈现与游戏内设置](xgc/acceptance/dawnline/README.md#原生窗口)
- [x] [游戏 UI 合批、按需重绘与菜单内存复验](xgc/acceptance/dawnline/README.md#设置菜单内存复验)
- [x] [运行时基础内存、图形设备选择与首屏基准](xgc/acceptance/dawnline/README.md#运行时基础内存与首屏)
- [x] [Windows 双文件独立导出、启动复验与旧版保护](xgc/acceptance/README.md#独立游戏导出)
- [x] [从空目录制作破晓航线、实窗续玩通关与独立导出](xgc/acceptance/dawnline/README.md)
- [x] [破晓航线 ZIP 解压回放与启动前逐文件核对](xgc/acceptance/dawnline/README.md#核对交接包)
- [ ] [其他开发者独立制作与干净 Windows 双账户交接](xgc/acceptance/dawnline/README.md#目标机交接)

### 核心优化 Goal

本轮优化项尚未登记。由 Core 在自己的工作分支登记优化项、实测依据和交接提交。见[并行开发约定](AGENTS.md#引擎核心与编辑器并行开发)。

### 编辑器 UI 框架重构

[执行计划与 Goal 启动指令](xgc/acceptance/m3-mouse/编辑器框架重构.md) / [任务顺序](Docs/差距分析.md#编辑器-ui-框架重构) / [进度读法](xgc/acceptance/m3-mouse/编辑器框架重构.md#进度与交接)

首个未验项为 UI14，当前推进 UI16，工作分支 `codex/xgc-ui-rebuild`。三档双屏拖出、停靠、回收、主窗和浮窗重启定位与读写失败后原位重试通过。两窗的单帧呈现请求及放大浮窗后拖至屏幕边缘、保存和重启已复核。两屏均为 96 DPI，下一步在混合 DPI 实机上往返并断开副屏重启。正式入口和截图已独立复验，业务面板与试玩待继续迁移。工程锁内复核、插件登记与移除、输入映射制作与手柄、回放与计时、框选、多分支复制、画布导航、灯槽、多选变换、动画、粒子曲线、过场、脚本创建和混音监听仍待 Core 审核。按[同步点](xgc/acceptance/m3-mouse/编辑器框架重构.md#四个同步点)吸收已验主线。

#### 基线、拆除与反射

- [ ] [UI01 冻结行为和性能基线](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui01-冻结行为和性能基线) 🟨 已验待合入 [原程序、工作量与缺测项](xgc/acceptance/m3-mouse/ui01.json) · M3 前台实窗 9/9、S5 小档、S6 功能通过。UI28 批量性能及显示延迟[待健康环境复验](xgc/acceptance/s5/README.md#恢复采集)。
- [ ] [UI02 锁定回归并拆除旧框架](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui02-锁定回归并拆除旧框架) [原库测试索引](xgc/acceptance/m3-mouse/scripts/list_baseline.py) 914 项 · [原操作抽查](xgc/acceptance/m3-mouse/ui02.tsv) 911/914（原版试玩 2 项、S6 改名 1 项失败，定位修正后单独复验通过）。[变换手势](xgc/acceptance/m3-mouse/README.md#变换手势事务)、[场景机位和拾取](xgc/acceptance/m3-mouse/README.md#观察机位与网格)、[层级选择和改父级](xgc/acceptance/m3-mouse/README.md#多选与改父级)、[对象创建与删除](xgc/acceptance/m3-mouse/README.md#对象编辑事务)、[改名草稿与写回保护](xgc/acceptance/m3-mouse/README.md#场景根和行内改名)、[模型创建与撤销](xgc/acceptance/m3-mouse/README.md#层级空白处创建)、[模型比例与剪辑](xgc/acceptance/m3-mouse/README.md#模型比例与剪辑)、[资源目录、筛选、缩略图与拖放](xgc/acceptance/m3-mouse/README.md#资源目录与缩略图)、[模型与脚本依赖](xgc/acceptance/m3-mouse/README.md#文件依赖检查)、[导入缓存与导出复核](xgc/acceptance/m3-mouse/README.md#模型和材质导入)、[资源选择、材质与音频改绑及缺失引用修复](xgc/acceptance/m3-mouse/README.md#资源选择工作窗口)、[脚本草稿与只读预检](xgc/acceptance/m3-mouse/README.md#新建-lua-脚本)、[脚本阅读与检索](xgc/acceptance/m3-mouse/README.md#展开脚本源码)、[挂载与分发顺序](xgc/acceptance/m3-mouse/README.md#脚本挂载与切场)、[字段定位文件](xgc/acceptance/m3-mouse/README.md#双击引用定位)、[引用分组、变体来源与只读返回](xgc/acceptance/m3-mouse/README.md#资源引用分组与返回)、[Inspector 字段与多选事务](xgc/acceptance/m3-mouse/README.md#共有字段与重置)、[组件、容器和方法](xgc/acceptance/m3-mouse/README.md#添加组件)、[插件来源与拒载](xgc/acceptance/m3-mouse/README.md#插件来源与启动授权)、[暂停对照](xgc/acceptance/m3-mouse/README.md#暂停字段对照)、[预制体实例、放置与写回](xgc/acceptance/m3-mouse/README.md#预制体实例与来源)、[场景切换、保存和工程另存](xgc/docs/modules/编辑器.md#保存与离开场景)、[创建工程、最近工程和场景登记](xgc/crates/xgc-editor/src/scene_ops/tests/projects.rs)已通过无窗口回归。场景三方比较、定位和插件目录只读子集通过。[原生试玩](xgc/docs/modules/编辑器.md#原生插件试玩)通过 300 步对照、坏关重试、同址换源和原版三档面板。新入口见 UI16，插件字段待 UI21。[设置与后台构建](xgc/docs/modules/编辑器.md#设置与后台构建)已验保存、冲突与导出重试，输入制作、手柄与左停靠 13 项只验原版。[日志和脚本诊断](xgc/docs/modules/编辑器.md#日志和脚本诊断)已验筛选、故障恢复与[实窗重载、定位和撤销](xgc/acceptance/m3-mouse/README.md#play-诊断与热重载)。[采样与选帧](xgc/docs/modules/编辑器.md#采样与选帧)已验会话隔离、缺测和缩放。[试玩时钟和双视口](xgc/docs/modules/编辑器.md#试玩时钟和双视口)已验会话时间、灯光刷新与[实窗单步和停止恢复](xgc/acceptance/m3-mouse/scripts/verify_game_view.py)、[安全区与缩放](xgc/acceptance/m3-mouse/scripts/verify_game_display.py)，Game 标题拖动 3 项只验原版。[工作区输入和首帧](xgc/docs/modules/编辑器.md#工作区输入和首帧)已验失焦、菜单、拖放、首帧和实窗布局恢复。三侧停靠、页签检索与窄窗菜单待新入口复验。[画布编辑与试按](xgc/docs/modules/编辑器.md#画布编辑与试按)已验快照、松键、重开、撤销、焦点和灯光。[粒子编辑与独立预览](xgc/acceptance/m3-mouse/README.md#粒子编辑与独立预览)已验场景隔离、字段原文与固定步。属性与动画组 243 项已核对原版，151 项本树尚无同名测试。[资源导入](xgc/acceptance/m3-mouse/README.md#模型和材质导入)已验取消、重试与过期结果。资源组 183 项已核对原版，本批 18 项待接回。场景组 173 项已核对原版。[层级检索、点击和返回](xgc/acceptance/m3-mouse/README.md#层级搜索与返回)已验隐藏目标保护和跨场景失效。[隔离、拾取与着色](xgc/acceptance/m3-mouse/README.md#场景显隐与拾取锁)已过三档离屏对照，实窗、分组、灯槽与画布制作等待接回。插件登记与移除等见[交接](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui02-锁定回归并拆除旧框架)。[实窗场景拖动](xgc/acceptance/m3-mouse/README.md#从空目录到两个场景)已验取消与保存，三档工程及整包的场景顺序通过。事件、动画图和 LOD 变体 9 项只验过原版。以上窗口验收均为拆除前记录。[最近一批测试统计](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui02-锁定回归并拆除旧框架)含默认项和单独验收项。另验[插件数值步进与重做](xgc/acceptance/m3-mouse/README.md#字段详情与还原)、原生试玩、[预制体三端](xgc/acceptance/m3-apply/README.md#原生项目三入口复验)、构建与存档。已核对[场景视图恢复与引用定位](xgc/docs/modules/编辑器.md#保存与离开场景)、嵌套字段还原、插件属性和另一实例整树还原，UI17–UI20 实窗待验。[五万实体打开](xgc/acceptance/s6/README.md#五万实体编辑回归)和材质逆序重开已复验。🟨 已验待合入 [拆除清单与宿主实窗](xgc/acceptance/m3-mouse/编辑器框架重构.md#拆除清单) · [场景刷新与材质快照回归](xgc/acceptance/m3-mouse/ui02-scene.zip)
- [ ] [UI03 复用反射类型与方法](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui03-复用反射类型与方法) 🟨 已验待合入 [控件属性与方法](xgc/docs/modules/编辑器.md#控件属性) · [滑块回归和接入前后对照](xgc/acceptance/m3-mouse/ui03.zip)。六项控件回归通过，CLI 导出、组件目录、世界哈希与插件登记保持不变。
- [ ] [UI04 控件树与实例反射](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui04-控件树与实例反射) 🟨 已验待合入 [控件树与实例](xgc/docs/modules/编辑器.md#控件属性) · [首次同步、依赖与隔离回归](xgc/acceptance/m3-mouse/ui04.zip)。移动保留身份，销毁、越权和越界均不能误改实例。

#### 窗口与绘制

- [ ] [UI05 原生窗口与共享设备](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui05-原生窗口与共享设备) 🟨 已验待合入 [双窗与共享设备](xgc/docs/modules/编辑器.md#原生窗口与共享设备) · [实窗、播放器与选卡回归](xgc/acceptance/m3-mouse/ui05.zip)。两窗独立缩放、停绘、恢复和关闭，共用场景设备与队列。
- [ ] [UI06 布局与局部更新](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui06-布局与局部更新) 🟨 已验待合入 [布局与局部更新](xgc/docs/modules/编辑器.md#布局与局部更新) · [边界与局部更新计数](xgc/acceptance/m3-mouse/ui06.zip)。悬停无需测量和排列，五组尺寸逐像素命中一致。
- [ ] [UI07 绘制与视口纹理](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui07-绘制与视口纹理) 🟨 已验待合入 [绘制与视口纹理](xgc/docs/modules/编辑器.md#绘制与视口纹理) · [双纹理实窗与截图](xgc/acceptance/m3-mouse/ui07.zip)。六组实窗与离屏像素一致。极小画幅的游戏 HUD 待 UI16 复核。
- [ ] [UI08 文字与字形回退](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui08-文字与字形回退) 🟨 已验待合入 [文字与字形回退](xgc/docs/modules/编辑器.md#文字与字形回退) · [三档文字与独立游戏回归](xgc/acceptance/m3-mouse/ui08.zip)。仅用随包字体时 390 个非空白样本都有笔画，三档与启用系统字体时的像素一致。

#### 交互与真实编辑

- [ ] [UI09 焦点与事件路由](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui09-焦点与事件路由) 🟨 已验待合入 [焦点与事件路由](xgc/docs/modules/编辑器.md#焦点与事件路由) · [键盘、双窗拖放与场景放置](xgc/acceptance/m3-mouse/ui09.zip)。输入专项 15 项通过，原清单 22 项的创作入口分阶段复验。
- [ ] [UI10 主题与通用控件](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui10-主题与通用控件) 🟨 已验待合入 [通用控件和复跑](xgc/docs/modules/编辑器.md#主题与通用控件)，[五万行虚拟列表](xgc/acceptance/m3-mouse/ui10-list.zip)峰值 27 个节点，[真实场景三档画面与输入](xgc/acceptance/m3-mouse/ui10.zip)覆盖 18 帧。
- [ ] [UI11 反射检查与属性编辑](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui11-反射检查与属性编辑) 🟨 已验待合入 [检查器与复跑](xgc/docs/modules/编辑器.md#反射检查与属性编辑)，[控件与组件专项、实窗和三档画面](xgc/acceptance/m3-mouse/ui11.zip)覆盖按钮编辑、取消和动态注册。
- [ ] [UI12 以真实工程验证最短编辑流程](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui12-以真实工程验证最短编辑流程) 🟨 已验待合入 [真实工程复跑](xgc/docs/modules/编辑器.md#真实工程拖动与重开)，[同步核对、实窗与回归](xgc/acceptance/m3-mouse/ui12.zip)覆盖三档拖动、取消、单步撤销、重做与保存重开。

#### 工作区与应用入口

- [ ] [UI13 统一工作区与停靠树](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui13-统一工作区与停靠树) 🟨 已验待合入 [三区操作与复跑](xgc/docs/modules/编辑器.md#工作区与停靠树)，[实窗与回归](xgc/acceptance/m3-mouse/ui13.zip)覆盖同窗拆分、页签检索、最大化、取消、隐藏和找回。
- [ ] [UI14 原生浮窗与个人布局](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui14-原生浮窗与个人布局) 🟨 部分通过 [三档实窗、布局与回归](xgc/acceptance/m3-mouse/ui14.zip)、[损坏布局与重试](xgc/acceptance/m3-mouse/ui14-recovery.zip)、[主窗和浮窗重启定位](xgc/acceptance/m3-mouse/ui14-placement.zip)、[双窗呈现与对照](xgc/acceptance/m3-mouse/ui14-presentation.zip)、[放大浮窗移至屏幕边缘](xgc/acceptance/m3-mouse/ui14-resize.zip)。缺真实混合 DPI 与断开副屏重启，见[复跑步骤](xgc/docs/modules/编辑器.md#原生浮窗与个人布局)。
- [ ] [UI15 接通唯一编辑器入口](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui15-接通唯一编辑器入口) 🟨 [正式进程与三档截图](xgc/acceptance/m3-mouse/ui15-entry.zip) · [连续输入对照](xgc/acceptance/m3-mouse/ui15-input.zip) · [首帧与输入时序](xgc/acceptance/m3-mouse/ui15-first.zip)。1280×720 实窗和截图 RGB 一致。六项首帧用例已对应新入口，两个场景三档共 24 处拾取、手柄和显隐通过。已修复松手后立即切页丢失操作。另复现合成拖动时离窗先于松手导致坐标失效。脚本检查预览并在松手前报告落点后，四份副本均通过切页、关闭保护、撤销重做与保存。另验保存重开。早前偶发拖动未生效和一次关窗超时缺事件记录，原因未定。待 UI14 实机复核。
- [ ] [UI16 双视口与试玩时钟](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui16-双视口与试玩时钟) 🟨 [应用时钟与三档实窗](xgc/acceptance/m3-mouse/ui16-clock.zip) · [复验](xgc/acceptance/m3-mouse/README.md#试玩控制)。工具栏、暂停单步、静音与停止恢复已验。单视口和同窗分屏的四个世界哈希逐步相同。第三次同步核对见计划。[Game 输入](xgc/acceptance/m3-mouse/ui16-input.zip)已验 64 个键、浮窗失焦和同坐标重新接管。[画幅与安全区](xgc/acceptance/m3-mouse/ui16-display.zip)已验八种尺寸、六档显示与裁剪后的 HUD 点击。[三档复验](xgc/acceptance/m3-mouse/README.md#游戏画幅与安全区)中，Lua 场景四步世界哈希及 1280×720 纹理与播放器实窗、无头回放一致。[相机取景与视锥](xgc/acceptance/m3-mouse/ui16-camera.zip)已验四种画幅像素、三档组件切换与固定，以及实窗停用、重开和启用。[复验步骤](xgc/acceptance/m3-mouse/README.md#相机画中画与视锥)用层级列表点选。[跨窗单步](xgc/acceptance/m3-mouse/ui16-windows.zip)已验三档单窗及双窗。每次点击只执行一步，失焦释放按键，停止后整窗还原。[双视口历史](xgc/acceptance/m3-mouse/ui16-history.zip)已修复进入试玩、切场和停止时的残影。105 帧共 165 次视口纹理对照零差异，三档实窗各两轮遮挡正确。[原生插件试玩](xgc/acceptance/m3-mouse/ui16-plugins.zip)已验三档暂停、单步、恢复、停止和显式授权边界，修复只读位置停在初值。[复验步骤](xgc/acceptance/m3-mouse/README.md#原生插件启动与试玩)区分窗口操作与独立 Player 轨迹。已复现损坏试玩存档的诊断挤掉文件名，已请求 Core 交接失败上报。待验真实触摸与手柄断开、存档和声音。

#### 编辑器功能迁移

- [ ] [UI17 层级与场景操作](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui17-层级与场景操作)
- [ ] [UI18 Inspector 与编辑事务](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui18-inspector-与编辑事务)
- [ ] [UI19 资源查找与导入](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui19-资源查找与导入)
- [ ] [UI20 资源预览与预制体](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui20-资源预览与预制体)
- [ ] [UI21 工程与场景生命周期](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui21-工程与场景生命周期)
- [ ] [UI22 偏好与构建工作流](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui22-偏好与构建工作流)
- [ ] [UI23 日志与诊断工具](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui23-日志与诊断工具)

#### 探针与依赖复核

- [ ] [UI24 恢复测试及实窗探针](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui24-恢复测试及实窗探针)
- [ ] [UI25 复核依赖与数据格式](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui25-复核依赖与数据格式)
- [ ] [UI26 固化依赖门禁](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui26-固化依赖门禁)

#### 整体验收与交付

- [ ] [UI27 全量操作与三档复核](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui27-全量操作与三档复核)
- [ ] [UI28 同机性能与呈现复测](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui28-同机性能与呈现复测)
- [ ] [UI29 干净构建与交付回归](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui29-干净构建与交付回归)
- [ ] [UI30 合入与远端核验](xgc/acceptance/m3-mouse/编辑器框架重构.md#ui30-合入与远端核验)

### 编辑器面板

- [x] [56 张基线截图逐图评审与可视化工具盘点](https://github.com/ZC-yycc/XGameEngine/blob/4de91ffbde160a397f05dd78c96918a06f7470ed/Docs/差距分析.md#逐图评审)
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
- [x] [搭关与调试布局、工作区反馈、个人布局保存和重启恢复](xgc/acceptance/m3-mouse/README.md#个人布局)
- [x] [个人吸附步长、导航灵敏度、场景快捷键与默认值恢复](xgc/acceptance/m3-mouse/README.md#场景工具偏好)
- [x] [场景局部与世界轴、分支中心与枢轴、旋转环、缩放倍率与取消](xgc/acceptance/m3-mouse/README.md#场景变换手柄)
- [x] [观察机位历史、最大化恢复、六向角轴、正交投影和世界网格](xgc/acceptance/m3-mouse/README.md#观察机位与网格)
- [x] [Scene 基色、世界法线、金属度、粗糙度和 UV 棋盘格](xgc/acceptance/m3-mouse/README.md#场景着色检查)
- [x] [Gizmos 组件筛选、图标、选择轮廓与线框、灯光、音源、相机和暂停碰撞检查](xgc/acceptance/m3-mouse/README.md#场景辅助线与暂停碰撞)
- [x] [试玩工具栏、输入释放、暂停与单步快捷键、步号和最近事件](xgc/acceptance/m3-mouse/README.md#试玩控制)
- [x] [Game 画幅、像素检视与平移、HUD 安全区和 Gizmos 入口](xgc/acceptance/m3-mouse/README.md#游戏画幅与安全区)
- [x] [暂停快照、编辑草稿逐字段对照、查找与复制](xgc/acceptance/m3-mouse/README.md#暂停字段对照)
- [x] [试玩控制与游戏内玩家设置隔离](xgc/acceptance/m3-mouse/README.md#试玩与玩家菜单隔离)
- [x] [Play Log 插件拒载、直接依赖、只读复核与复制报告](xgc/acceptance/m3-mouse/README.md#play-诊断与热重载)
- [x] [Play Log 热重载版本、逐槽定位与报错行留存](xgc/acceptance/m3-mouse/README.md#play-诊断与热重载)
- [x] [Play Log 磁盘比对、源码刷新与外部编辑器定位](xgc/acceptance/m3-mouse/README.md#play-诊断与热重载)
- [x] [Play Log 未解决脚本错误计数、清空历史与恢复步](xgc/acceptance/m3-mouse/README.md#play-诊断与热重载)
- [x] [Play Log 来源、严重度、记录详情与双击返回](xgc/acceptance/m3-mouse/README.md#play-诊断与热重载)
- [x] [Stats 双视图统计、冻结与 Profiler 逐帧检查](xgc/acceptance/m3-mouse/README.md#游戏统计与选帧)
- [x] [工程名、画面与质量设置写入、冲突保护和整包画面对照](xgc/acceptance/m3-mouse/README.md#工程设置)
- [x] [输入映射选取与预览、物理层、内容目录和搜索顺序编辑与整包回读](xgc/acceptance/m3-mouse/README.md#工程设置)
- [x] [Windows 构建配置复用、依赖定位、阶段进度、启动复验、产物差异和旧包保护](xgc/acceptance/m3-mouse/README.md#windows-构建配置)
- [x] [Build Profiles 体检字段定位、过期引用拒绝与跨关草稿保护](xgc/acceptance/m3-mouse/README.md#windows-构建配置)
- [x] [设置、场景列表和构建页签重排、跨区移动、最大化与四列布局](xgc/acceptance/m3-mouse/README.md#个人布局)
- [x] [Hierarchy、Inspector、Content Browser 和 Play Log 独立停靠、找回和重启复位](xgc/acceptance/m3-mouse/README.md#个人布局)
- [ ] [专用分区移动与放大、Scene 工具、Gizmos 和 Stats 工作窗口](Docs/差距分析.md#unity-窗口与-ue-视觉)
- [x] [Content Browser 目录、收藏、多类型检索、同名消歧与模型材质缩略图](xgc/acceptance/m3-mouse/README.md#资源目录与缩略图)
- [x] [Content Browser 完整检索、清除后返回选中行与 GUID 移动复查](xgc/acceptance/m3-mouse/README.md#资源目录与缩略图)
- [x] [Dependencies 双向查看 glTF 外链、Lua 字面量、字段引用及缺失恢复](xgc/acceptance/m3-mouse/README.md#文件依赖检查)
- [x] [Asset Import 后台导入、按依赖增量重建、失败恢复与另存 GLB 或材质](xgc/acceptance/m3-mouse/README.md#模型和材质导入)
- [x] [预制体卡片与 Scene 拖放、落点预览、取消和换源保护](xgc/acceptance/m3-mouse/README.md#从资源放置预制体)
- [x] [Resource Picker 停靠与找回、绑定目标校验和模型名称草稿保护](xgc/acceptance/m3-mouse/README.md#资源选择工作窗口)
- [x] [材质球与目标网格受光对照、覆盖来源及刷新恢复](xgc/acceptance/m3-mouse/README.md#材质受光对照)
- [x] [模型尺寸、标尺、剪辑预览与拾取复验](xgc/acceptance/m3-mouse/README.md#模型比例与剪辑)
- [x] [脚本只读全文、长行查找、错误定位和刷新](xgc/acceptance/m3-mouse/README.md#展开脚本源码)
- [x] [波形时间刻度、区间试听和设备播放头](xgc/acceptance/m3-mouse/README.md#音频区间试听)
- [x] [资源反查、预制体来源链、脚本槽位核对与返回](xgc/acceptance/m3-mouse/README.md#资源引用分组与返回)
- [x] [预制体写回窗口、共享实例和依赖变体核对](xgc/acceptance/m3-apply/README.md#写回预览与确认)
- [x] [预制体根坐标、悬浮预览与精确放置](xgc/acceptance/m3-mouse/README.md#从资源放置预制体)
- [ ] [工程与交付交互](Docs/差距分析.md#工程与交付)
- [ ] [布局、运行预览与诊断恢复](Docs/差距分析.md#运行与诊断)
- [ ] [资源依赖、内容创作、运行分析与回放工具](Docs/差距分析.md#尚缺的可视化工具)

### 验收状态

- [x] [M1 Agent 执行与回放](xgc/acceptance/m1/README.md)
- [x] [M2 三关项目与固定步验收工具](xgc/acceptance/m2-course/README.md)
- [x] [M3 预制体写回](xgc/acceptance/m3-apply/README.md)与[实窗编辑](xgc/acceptance/m3-mouse/README.md)
- [x] [M4 脚本绑定](Docs/脚本API.md)与[装载失败回滚](xgc/acceptance/m4-scene-failure/README.md)
- [x] [M5 同机微基准](xgc/bench/README.md)与[六场景联合验收工具](xgc/acceptance/README.md#六场景中档联合验收)
- [ ] [M3 连续提交的显示延迟超限与复验](xgc/acceptance/s6/README.md#连续提交与超限复现)
- [ ] [M5 六场景同版本、同批中档与发布档验收，含首次进入分区](xgc/acceptance/README.md#六场景中档联合验收)
- [ ] [M1 缺 12 月 9 日 200 行原始回包与 token 账本，暂缓](xgc/acceptance/m1/README.md)
- [ ] [M6 第二台物理机复验暂缓，正式签发与接收端验签另验](xgc/acceptance/m6-real/README.md#跨构建机增量复验)

早期阶段详见 [2026-12-28 首次切换时的原始台账](https://github.com/ZC-yycc/XGameEngine/blob/5999f028b578facf2f90500ec2324182918f0021/ROADMAP.md)。
