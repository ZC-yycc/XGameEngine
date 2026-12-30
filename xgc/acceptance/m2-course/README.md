# 远岸接力

从原生 XGame 项目复用角色控制脚本、HUD 图层和提示音生成三关独立项目。生成器使用 XGC 的组件构造与存储 API 写入新目录。

- 潮汐栈道用 WASD 沿折返栈道依次经过 13 座潮标。通过出口后按 Enter 继续。
- 云桥峡谷在橙色起跳线前沿 W 前进，配合 Space 跳过 15 处断桥。通过出口后按 Enter 继续。
- 中继站按 HUD 的方向和距离找到亮起的终端。靠近后按 Enter 接通，共八处。沿导线走到出口，即可看到全线通电画面。

前两关用 WASD 移动、Space 跳跃。任何关卡都能在完成前按 R 回到最近的检查点，坠落也会自动返回。

## 生成与游玩

从仓库根目录用 Windows MSVC Cargo 构建。接力仅提取角色、HUD 和相关资产，不复制或加载行为 DLL。以下命令写入新的 `tmp` 子目录。

```powershell
cargo build --manifest-path xgc/Cargo.toml --locked --offline -p xgc-cli -p xgc-player
cargo build --manifest-path xgc/Cargo.toml --locked --offline -p xgc-cli --example m2_course
& '.\一键构建.cmd' -PrepareProject -Offline
.\xgc\target\debug\examples\m2_course.exe projects/XGame tmp/xgc-m2-course
.\xgc\target\debug\xgc.exe check tmp/xgc-m2-course
.\xgc\target\debug\xgc-player.exe tmp/xgc-m2-course
```

加 `--scene skybridge` 或 `--scene relay-yard` 可以直接进入指定关卡。打包时运行 `xgc pack tmp/xgc-m2-course tmp/xgc-m2-package`，把播放器路径参数换成 `tmp/xgc-m2-package` 即可玩整包。

## 重跑验收

在有图形桌面和活动音频设备的 Windows 机器上，从仓库根目录执行。

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -File xgc/acceptance/m2-course/verify.ps1 -OutDir tmp/xgc-m2-recheck
```

脚本从原生项目生成、体检和打包，串行运行两个无头入口和两个窗口入口。原生运行后只移走生成的三关工程，再用整包跑同一路线。每次窗口回放约 10 分 21 秒。`-CompareOnly` 可对现有取证目录重跑比对。

[输入记录](input.txt)首个有效行是 `frames 37255`，后续每行是 `<从 1 起的固定步> <键名> <down|up>`，允许 `#` 注释。同一步的边沿按文件顺序送入标准键盘桥。播放器用 `--replay <输入文件> <新证据目录>` 读取记录，加位置参数 `37255` 走无头入口，加 `--capture 1222,11795,12308,22595,23808,37255` 输出指定步的游戏视口和 HUD 文本。无头回放只在指定截图步绘制。三关使用固定曝光并关闭 TAA，窗口和无头可以在同一固定步对比像素。

### 回放画幅与指针

在帧数之后、首个输入之前可各写一次 `viewport 宽 高` 和 `language 语言代码`。每边 1 到 4096 像素，默认 1280×720。语言只影响当前自动化会话。原生窗口须能原尺寸显示，否则加帧数参数使用无头回放。

```text
frames 5
viewport 640 720
language ja
2 pointer down 320 360
3 pointer up 1 1
4 pointer move 320 360
5 pointer down 320 360
5 pointer up 320 360
```

坐标从游戏画面左上角的 (0, 0) 起，须为画面内的整数。每次按下或松开左键都先定位指针。同一步可混合键盘和指针事件。输入倒序、越界、重复设置或语言未知时，先修正记录再运行，错误不会占用输出目录。

[参考目录](golden/)保存整条轨迹的 SHA-256、有序路标、终态、六张视口图及对应 HUD 文本。严格图像比对使用 `gpu.txt` 对应的适配器、驱动和本机字体。轨迹包含每步的场景、世界哈希和软件混音的样本数与哈希，窗口日志还记录实际运行时长、视口绘制次数和音频设备状态。

### 回放触摸输入

按 `步号 touch 编号 阶段 x y 压力` 记录。编号为非负整数，压力按千分比取 0 到 1000，坐标与指针相同。先用 `1 touch 7 down 120 100 500` 按下，再用 `2 touch 7 move 180 120 400` 移动，最后用 `3 touch 7 up 180 120 0` 松开或用 `cancel` 取消。各触点独立配对。左键按住期间不能开始触摸，触摸期间也不能发送指针事件。[双指样例](../dawnline/touch_route.py)演示了同一步短按。

### 回放手柄输入

先用 `1 pad connect` 连接，再用 `2 pad South down`、`3 pad South up` 表示按下与松开。用 `4 axis LeftX 20000` 写入摇杆整数采样（−32768 到 32767），扳机如 `5 axis RightTrigger 255` 的范围为 0 到 255。回中写 0，用 `6 pad disconnect` 模拟拔掉。离线时不能再发按键或轴值。见[可用名称与映射](../../docs/user-guide.md#手柄输入)。

## 原生项目复验

2026-12-28 使用提交 `1a858fea` 的 XGC，从 XGame 直接派生三关。原生项目与整包各完成 37,255 步无头回放，45 个有序路标、完整轨迹摘要、六帧 PNG 和对应 HUD 与参考一致，终态均为 `91ecc2a55404b1c3`。这轮未重跑三关实窗计时。
