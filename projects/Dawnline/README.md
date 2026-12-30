# 破晓航线 · Dawnline

> **体裁为游戏指南。** 一关横向跳台游戏。沿山脊点亮三座信标，让飞船启航。Windows 64 位版使用 [XGC 独立导出](../../xgc/docs/user-guide.md#导出-windows-独立游戏)。

## 玩一关

解压完整的 `Dawnline-Windows` 文件夹，保留 `package`、`game.json` 和 `LICENSES.txt`。双击 **Dawnline.exe**。按 Esc 打开[游戏设置](../../xgc/docs/user-guide.md#玩家设置)，可以切换简体中文、繁體中文、English、日本語、한국어、Русский 并保存偏好。改键后按画面下方的提示操作。

| 想做什么 | 默认操作 |
|---|---|
| 过平台 | A、D 左右移动。按住 D 前进，脚下到达橙色双线时按一下空格。落地后松开空格再跳 |
| 记录进度 | 第 2、5、8 跳落到信标附近，晶体变青。看到画面上方“进度已保存”后可关窗，下次启动会续玩。写入失败时可[重试保存](../../xgc/docs/user-guide.md#用户数据与存档) |
| 踩空或走错 | 坠落自动返回。按 R 也能回到最近的信标，尚未点亮时回起点 |
| 通关后再玩 | 关闭后重开仍显示飞船。按 E 或点“再玩一次”会把本局进度重置到起点 |

正式进度保存在 `%LOCALAPPDATA%\XGC\Player\623097838b893f463bee78f4be207939\Saves\ridge.sav`。同一用户的设置在相邻的 `settings.json` 中。编辑器 Play 和自动回放各用自己的目录。

## 编辑与导出

先按[根目录指南](../../README.md#在-windows-上构建和运行)构建 XGC。以下命令从仓库根目录执行。此工程有独立的[原生清单](project.xgc)，无需生成 XGame 清单或授权插件。

```powershell
& .\dist\XGC\xgc-editor.exe .\projects\Dawnline
```

保存后可在编辑器中选择 **导出游戏**。如需明确输出到 `dist`，也可运行以下命令。

```powershell
& .\dist\XGC\xgc.exe export-game .\projects\Dawnline .\dist\Dawnline-Windows
if ($LASTEXITCODE) { throw '导出失败，请查看体检和打包日志' }
```

| 要修改的内容 | 从这里看 |
|---|---|
| 跳台、碰撞体、信标和跟随镜头 | [Ridge 场景](scenes/Ridge.json)和 [Courier.lua](Scripts/Courier.lua)。保留三个信标的名称，调整高度时同步检查落脚点和坠落判定 |
| 通关、飞船和重玩按钮 | [Summit 场景](scenes/Summit.json)和 [Summit.lua](Scripts/Summit.lua) |
| 按键、六语和资源 | [动作映射](input.ron)、[词条表](locales.ron)、[模型与音效](Resources)及配套的 `.meta` |
| 交付 | [导出配置](export.windows.json)、[素材来源](PROJECT-LICENSES.txt)和[独立验收](../../xgc/acceptance/dawnline/README.md) |

从此工程开始制作另一款游戏时，用[另存为独立工程](../../xgc/docs/user-guide.md#识别和另存工程)分配新的游戏身份，以免共用玩家进度。
