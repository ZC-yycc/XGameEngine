# XGC 运行流程

> **体裁为流程参考。** 本文描述当前工作区的项目、运行与发布路径。使用步骤见 [README](README.md)，模块索引见 [xgc/AGENTS.md](xgc/AGENTS.md)。

## 项目和插件

1. `tools/build-release.ps1` 调用 Cargo，分别构建 [XGC 工作区](xgc/Cargo.toml) 和[原生行为库](xgc/examples/behaviors-plugin/Cargo.toml)。项目源码没有独立的 Rust 引擎依赖。
2. `-PrepareProject` 在源码项目生成原生清单和插件文件。默认构建在暂存目录准备发布副本。两者共用 [release.ps1](tools/release.ps1)，把库和描述的 SHA-256 写进清单。宿主只读已生成的清单。
3. 原生清单中的 `scene_catalog` 将关卡逻辑名映射到 JSON 世界文件。逻辑名中的 `.ron` 保留脚本契约，场景数据只从登记的 JSON 文件读取。迁移时的 ID 对照见 [entity-id-map.json](projects/XGame/entity-id-map.json)。
4. 组件描述供编辑和体检使用。加载原生代码时，宿主还要求调用者提供 DLL 和描述两个摘要，逐项核对后才可执行。

## 从固定步到呈现

- [xgc-store](xgc/crates/xgc-store/src) 读写项目与场景，[xgc-world](xgc/crates/xgc-world/src) 保存实体、组件和反射数据。
- 编辑器 Play、播放器和无头回放共用 [xgc-host](xgc/crates/xgc-host/src) 的 `ScriptedRunner`。固定步执行计划可从 `xgc plan` 检查。脚本、原生组件和物理都通过宿主进入调度，帧末统一处理存读档和切关。
- [渲染器](xgc/crates/xgc-render/src) 负责可见性、模型预取、阴影与图形通道。无头逻辑回放检查状态哈希，窗口呈现与像素对照另有[验收入口](xgc/acceptance/README.md)。

## 构建和发布

双击入口运行 [构建脚本](tools/build-release.ps1)，完成原生项目体检、整包生成、可选签发和切换前回放。只有验证成功才替换 `dist/XGC`。发布目录含编辑用项目副本、独立游戏包、编辑器、播放器、CLI 和明确授权的启动脚本。构建失败、旧目录归属不明或回放不一致时不可把暂存目录当作交付物。

[产品构建工作流](.github/workflows/ci.yml) 使用桌面同一入口，另测搬迁回放及源码项目初始化。[XGC 工作流](.github/workflows/xgc.yml) 负责代码检查、回归、性能对照和隔离回滚。旧引擎只在独立检出的冻结版本中构建，迁移回归只在临时目录读取原始输入。
