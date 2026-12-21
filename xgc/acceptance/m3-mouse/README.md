# M3 鼠标手势与三档窗口验收

## 2026-12-21 实窗复验

MSVC Debug，Windows 双屏，缩放 100%。每项从同一 LanternHarbor 副本开始，Win32 实测客户区，选中 `5 DockPostB`，点对应的工具栏模式，从红色 X 轴端点按下、移动八次并松手。手柄位移根据 16:9 视口中一个世界单位的投影长度取整。三档均保持默认吸附。

| 客户区 | 端点坐标、水平位移 | 平移位置 | 绕 X 轴旋转 | X 缩放 | 保存 / Undo / Redo / check |
|---|---|---|---|---|---|
| [1280×720](evidence/20261221/1280-scale.png) | (676, 336)，−26 px | (−3, 0.5, 3.5) | 90° | 1.2 | 3/3 通过 |
| [1440×720](evidence/20261221/1440-rotate.png) | (778, 328)，−33 px | (−3, 0.5, 3.5) | 90° | 1.2 | 3/3 通过 |
| [1920×720](evidence/20261221/1920-move.png) | (1062, 310)，−46 px | (−3, 0.5, 3.5) | 90° | 1.2 | 3/3 通过 |

[九组原始数值、检查输出和 SHA-256](evidence/20261221/results.json)。原生窗口逐档检查了工具栏、层级选中行、视口手柄、Inspector 数值和已保存状态，未发现跨面板溢出。每次拖动只改变实体 5 的目标字段、对应的全局变换与修订号，其他内容与未编辑就保存的基准一致。撤销一次后保存，九份文件都恢复为基准字节。重做一次后保存，各自逐字节恢复到本次编辑的文件。关闭后再次核对并运行 `xgc check`，九次均为 0 问题。

手势中跨过吸附刻度的次数会随窗口和采样变化，场景修订为 2–8，因此不同宽度之间不比文件哈希。实测旋转四元数的 X 分量跨档最大差异约 5.96×10⁻⁸，数值断言容差 10⁻⁵。此次验证编辑态界面和落盘。S6 的 50k 实体性能与帧尾计量另测。

### 复跑

在空闲的 Windows 图形桌面执行，需要 Python 3.12 和 Pillow。脚本只操作本次启动的编辑器，给每个手势创建新项目副本，输入前检查前台窗口、指针位置和遮挡。默认客户区从屏幕 x=0 开始，双屏可用 `--left 1920` 指定右屏。输出目录必须尚不存在。

```powershell
cargo build --manifest-path xgc/Cargo.toml --locked --offline -p xgc-cli -p xgc-editor
python -X utf8 xgc/acceptance/m3-mouse/scripts/verify.py tmp/mouse-recheck
cargo test --manifest-path xgc/Cargo.toml -p xgc-editor --lib gizmo_tests --locked --offline
```

可用 `--width 1440 --mode rotate` 单独复测一项。验收机完整副本及选中、拖动、保存三个时点的截图位于 `tmp/xgc-goal-1221/matrix-2/`。保存等待文件实际替换，避免固定延迟读到旧文件或 Windows 文件共享冲突。

## 2026-12-18 平移回归

- 旧实现的 egui 指针事件回归中，60 px 拖动只移动约 0.128 世界单位（见 `evidence/gizmo-test-red-old.log`）。
- 修复后真拖动 60 px 沿 +X 轴从 `(-4.05, 0.55, 3.30)` 移到 `(-2.00, 0.50, 3.50)`（按 0.5 吸附），
  Inspector 与视口 gizmo 同步跟随，点 `Save` 后状态栏显示「已保存」，场景落盘哈希变化。真鼠标旧版未取得同一手势的落盘回执。
- 同一修复叠加 `RawInput` 回归测试：旧实现 1 失败、新实现 1 通过。

## 根因与修复

`crates/xgc-editor/src/app.rs` 的 gizmo 拖拽旧代码每帧取 `Response::drag_delta()` 当作**整次手势的位移**，
再以起始姿态为基准重算。egui 0.30 的 `drag_delta()` 是**本帧增量**，于是 6 帧 × 10 px 的拖动每帧都被
覆盖，只剩最后一帧的 10 px（`0.1283`）；旋转增量与吸附也因此只按最后一帧计算。

修复见 [app.rs](../../crates/xgc-editor/src/app.rs)：

- 拖拽状态记录 `accumulated`（整次手势累计轴向位移）与 `applied_rotation`（已应用角度）；
- 平移 / 缩放从 `accumulated` 计算并吸附，避免逐帧重算覆盖；
- 旋转以「累计目标角」与「已应用角」之差做增量施加，再更新 `applied_rotation`；
- `gizmo_tests` 用 egui `RawInput` 注入 6 次移动 × 10 px 的**真实事件流**（不是直接调函数），无吸附时断言
  `x ≈ 60 / pixels_per_unit`；旧实现 `0.1283` 红、新实现绿。

回归用例位于 [gizmo_tests.rs](../../crates/xgc-editor/src/app/gizmo_tests.rs)，覆盖多帧平移的事件流。旋转和缩放的实窗复验见上表。

### 首次平移证据

首次验收在 `29c5567` 所含的 `scripts/mouse.ps1` 中启动 `xgc/target/debug/xgc-editor.exe <项目副本>`，用 Win32 `SetCursorPos` /
`mouse_event` 依次执行：

1. 激活窗口并把窗口移到 `(0, 120)`（避开当时遮挡视口的第三方置顶窗口）；
2. 点层级行 `5 DockPostB`（局部 60,284）→ `selected.png`（Inspector 显示 Entity 5）；
3. 在红色 X 手柄（局部 683,367）按下，脚本分 12 次移动左移 60 px，抬起 → `dragged.png`；
4. 两次点击 `Save`（局部 676,41）→ `saved.png`（状态栏「已保存」）。

`evidence/mouse.json` 记录窗口矩形 `left=0, top=120, width=1296, height=759`。保存后的
场景原件为 `evidence/saved-harbor.json`。测试用项目副本
`tmp/xgc-m3-mouse/project-green/`（由 `xgc/acceptance/real-project/LanternHarbor-xgc/` 复制，副本删
`.xgc-project.lock`）。

### 落盘差异

| 项 | 拖拽前（原项目 `scenes/harbor.json`） | 拖拽保存后 |
|---|---|---|
| SHA-256 | `1bb7023a70f4a8315ef53085916a52f89885de4352b7889a8ef3e59139077c4a` | `0edc739d53f9512abef31466202d658b0cb8fa11378c2f9832ab326c517434b6` |
| Entity 5 `core.transform.position` | `[-4.05, 0.55, 3.30]` | `[-2.00, 0.50, 3.50]` |
| Entity 5 `revision` | `0` | `5` |
| Entity 5 `rotation` / `scale` | `[0,0,0,1]` / `[0.18,1.10,0.18]` | 不变 |
| 场景 `revision` | `0` | `5` |

其余实体的差异只有**保存规范化**：组件数组顺序变化、运行期推导组件（如 UI 的 rect/clip/visible 默认值）
被显式写出。未拖拽的 Save 探针 `evidence/save-probe-harbor.json` 也把 `1bb7023a…` 写成
`4ba4801751f417091b06760bbaab9b541b110179eac323e3ddcc9ebd1c18c82c`，说明这与拖拽无关，是既有写盘行为；逐实体比较两次保存的组件、修订及 ID，只有 Entity 5 发生变化。

`core.global_transform` 同步为 `[-2.00, 0.50, 3.50]`，与 `core.transform` 一致（Entity 5 无父节点）。

### 红/绿

- 红（旧 `app.rs` + 新测试）：`evidence/gizmo-test-red-old.log`
  `期望 x≈0.770，实际 [0.1283001, 0.0, 0.0]`，`test result: FAILED`，退出码 101。
- 绿（修复版）：`evidence/gizmo-test-green.log`
  `test app::gizmo_tests::real_pointer_drag_accumulates_whole_gesture ... ok`，
  `test result: ok. 1 passed; 0 failed; ... 36 filtered out`，退出码 0。
  2026-12-21 当前源码的 [复验日志](evidence/current-gizmo.log) 同样 1 passed、0 failed。
- 真鼠标：`evidence/{selected,dragged,saved}.png`、`evidence/mouse.json`。
  `saved.png` 状态栏为「已保存」，`harbor.json` 哈希见上表。
