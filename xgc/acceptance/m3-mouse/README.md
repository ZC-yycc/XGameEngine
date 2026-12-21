# M3 真鼠标拖拽验收（CUTOVER M3 第 5 项）

无头测试与 `gizmo_tests` 的 `RawInput` 合成事件都经过 egui 的输入路径，但 CUTOVER M3 第 5 项要求**一次真实
鼠标拖动**（Win32 光标 + 按下/移动/抬起），并落盘验证。本目录保存 2026-12-18 04:22 的实测证据。

## 结论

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

回归用例位于 [gizmo_tests.rs](../../crates/xgc-editor/src/app/gizmo_tests.rs)，覆盖多帧平移的事件流。旋转和缩放未做同一口径的真鼠标落盘测量。

## 真鼠标证据

`scripts/mouse.ps1` 启动 `xgc/target/debug/xgc-editor.exe <项目副本>`，用 Win32 `SetCursorPos` /
`mouse_event` 依次执行：

1. 激活窗口并把窗口移到 `(0, 120)`（避开桌面置顶的 `Pawmail` 窗口，见下）；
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

## 红/绿

- 红（旧 `app.rs` + 新测试）：`evidence/gizmo-test-red-old.log`
  `期望 x≈0.770，实际 [0.1283001, 0.0, 0.0]`，`test result: FAILED`，退出码 101。
- 绿（修复版）：`evidence/gizmo-test-green.log`
  `test app::gizmo_tests::real_pointer_drag_accumulates_whole_gesture ... ok`，
  `test result: ok. 1 passed; 0 failed; ... 36 filtered out`，退出码 0。
  2026-12-21 当前源码的 [复验日志](evidence/current-gizmo.log) 同样 1 passed、0 failed。
- 真鼠标：`evidence/{selected,dragged,saved}.png`、`evidence/mouse.json`。
  `saved.png` 状态栏为「已保存」，`harbor.json` 哈希见上表。

## 环境说明

- 测试机屏幕上有第三方置顶桌宠窗口 `Pawmail`（Tauri，pid 15024，rect `589,228–756,420`）。它先后遮住过
  层级列表和视口：窗口在 `(600,120)` 时点击行会落到它上面，导致未选中（`tmp/xgc-m3-mouse/drag-1`、`drag-green`
  失败尝试）。最终把编辑器窗口移到 `(0,120)` 后完成；`evidence/*.png` 里仍能看到桌宠叠加，那是桌面
  第三方窗口，不属于编辑器或项目。复测时如遇同一问题，请关闭该桌宠或换无遮挡窗口位置。
- 运行命令（在仓库根）：
  ```powershell
  cargo build --manifest-path xgc/Cargo.toml -p xgc-editor --locked --offline
  powershell -ExecutionPolicy Bypass -File xgc/acceptance/m3-mouse/scripts/mouse.ps1 `
    -Exe "xgc/target/debug/xgc-editor.exe" -Project "<LanternHarbor 项目副本>" `
    -OutDir "tmp/mouse-run" -Drag -HandleX 683 -HandleY 367 -DragX -60 -DragY 0
  ```
  注意：真鼠标脚本依赖当前 1296×759 窗口、`DockPostB` 行与 gizmo 屏幕坐标；换布局/分辨率需重算坐标。
  回归测试（不依赖窗口）：
  ```powershell
  cargo test --manifest-path xgc/Cargo.toml -p xgc-editor --lib gizmo_tests --locked --offline
  ```
- `scripts/` 保存真鼠标输入序列 `mouse.ps1`。验收时的两个源文件直接由提交记录追溯；其原始文件 SHA-256 分别为
  `79c7e1d850d153a76f9cbfb5e77bc06477ff1e9ee11a503980def0142bc490b5`（`app.rs`）与
  `30869ffa7510686dc939cb5c90909279e6ee4295f2c50826962c7b7f6d44ade8`（`gizmo_tests.rs`，含本机行尾编码）。
