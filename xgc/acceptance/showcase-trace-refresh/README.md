# Showcase 轨迹参考更新（2026-12-21）

冻结 `7da5eba` 的 CLI 从当时的 `projects/XGame/Scenes/showcase.ron` 单文件迁出并回放 150 步，生成的 152 行轨迹与之前的仓库参考逐字节一致。`7f311fe` 接入材质覆盖后的磁盘组件与状态哈希后，原参考尚未同步，出现从第 0 步即分叉的哈希。

冻结与当前版本分别生成 0、1、2、5、10、30、60、100、150、200、300 步完整世界快照。[机读审计结果](material-field-audit.json)中每组仅多出 10 个 `render.material` 各自的 `metallic`、`metallic_override`、`roughness_override`，共 30 个字段。其余字段、实体、组件集合、所有修订号和世界元数据都相等。当前 1/4 线程的 152 行轨迹逐字相等。

因此将仓库 `trace.txt` 更新为当前 schema 的参考。提交的截图参考沿用既有资料，本机重新生成的旧端四张截图与相同适配器指纹的门禁均通过。参见 [本机严格 gate](strict-gate.log)、[仓库截图参考 gate](repo-gate.log)及[验收指纹](env.json)。

## 复跑快照审计

需要从 `7da5eba` 构建的冻结 CLI 和当前 CLI。在仓库根目录准备新的 `$out`，两者指定同一旧端场景及项目资产根。以下为 PowerShell 命令，`$oldXgc` 与 `$newXgc` 指向相应的已构建可执行程序：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File tools/restore-migration-inputs.ps1
& $oldXgc migrate tmp/xgc-migration-inputs/XGame/Scenes/showcase.ron "$out/showcase-frozen-7da5eba.json"
& $newXgc migrate tmp/xgc-migration-inputs/XGame/Scenes/showcase.ron "$out/showcase.json"
foreach ($frame in @(1, 2, 5, 10, 30, 60, 100, 150, 200, 300)) {
    & $oldXgc run-scripts "$out/showcase-frozen-7da5eba.json" tmp/xgc-migration-inputs/XGame $frame "$out/showcase-frozen-7da5eba-step$frame.json"
    & $newXgc run-scripts "$out/showcase.json" tmp/xgc-migration-inputs/XGame $frame "$out/showcase-current-step$frame.json"
}
python xgc/acceptance/showcase-trace-refresh/audit.py $out
```

旧哈希首尾为 `b649435388a25b18` / `19365a37847bb10b`，新哈希为 `f663a541a7c8a431` / `db983798872c6110`。新轨迹规范 LF SHA-256 `58d48939881178bea6e307adb354f18edd78d73bd8a9d9340a78eb8e5e8d4c6b`。
