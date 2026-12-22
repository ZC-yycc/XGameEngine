# G2 编辑器无头视口截图

这组截图由当前 XGC 编辑器二进制直接生成，打开迁出后的 `LanternHarbor-xgc` 项目，
不创建原生窗口，也不写项目文件。`--ui-shot` 复用编辑器自己的工具栏、层级、Inspector
和生产 Renderer 视口绘制路径，固定生成 1280、1440、1920 三档宽度和 720 高度的 PNG。

```powershell
$project = "xgc/acceptance/real-project/LanternHarbor-xgc"
foreach ($width in 1280, 1440, 1920) {
  .\xgc\target\debug\xgc-editor.exe $project `
    --ui-shot "xgc/acceptance/m6-real/evidence/g2-editor-ui-shot/lanternharbor-${width}x720.png" `
    --ui-size "${width}x720"
}
```

三档命令退出码均为 0，PNG 的 SHA-256 固定在 [`SHA256SUMS.txt`](SHA256SUMS.txt)。截图是只读
合成，中央区域来自真实场景纹理，使用 800×450 的生产 Renderer 视口并适配到窗口中央。
该收据关闭无头视口渲染子项，但没有覆盖原生窗口交换链、真实鼠标操控和 present 时刻，
这些门槛继续由独立验收负责。
