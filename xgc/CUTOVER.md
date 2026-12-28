# XGC 产品与验收记录

## 产品切换

主线仅构建 [XGC 工作区](Cargo.toml) 和 [XGame 原生插件](examples/behaviors-plugin/README.md)。工作区的编译、测试和交付都能从当前检出运行，无需读取 Git 历史。项目体检只接受原生项目、当前世界或内建 schema。项目清单、世界、预制体和游戏包的版本以[参考手册](docs/reference.md)为准。

### XGame 项目与行为

[项目模板](../projects/XGame/project.xgc.in)登记 4 个场景、35 个实体，项目另含 1 个预制体、8 个脚本和 18 个资产。场景键与 JSON 文件名一致。编辑器 Play、播放器和 CLI 都通过共同宿主加载行为。每次构建在发布前检查 DLL 和描述摘要、300 步组件场景的原生与整包状态及生命周期。完整多场景回放见 [M6 示例](acceptance/m6-samples/README.md)。

| 场景 | 固定步数 | 终态哈希 |
|---|---:|---|
| `scenes/showcase.json` | 300 | `9aa5fcdd560eef2b` |
| `scenes/character.json` | 300 | `3fd4dc6216db05a7` |
| `scenes/components.json` | 300 | `24cbb54fb1a09fc6` |
| `scenes/sandbox.json` | 300 | `2cbe12014f40781d` |

表中各场景均未注入输入。带录制的游玩测试单独比对。行为测试按 60 Hz、每秒 75 度旋转与 0.5 Hz 上下运动计算七个检查点，比较姿势、生命周期及两轮逐步世界摘要。未授权或授权摘要不匹配的库必须拒载。

### 发布与恢复

[LanternHarbor](acceptance/real-project/README.md)的基包与候选包使用同一原生项目和两份有实际差异的脚本。两者分别签发、单独核验，逐步比对 895 步状态与音频，并验证中断后可以恢复基包。流程见[原生签名包隔离回滚](acceptance/m6-real/README.md#原生签名包隔离回滚)和[跨构建机增量复验](acceptance/m6-real/README.md#跨构建机增量复验)。

### S5 流式遍历基线

首区预取、逐帧提交、分区校验、工作集和显存独立计量。参阅 [S5 实测](acceptance/s5/README.md)。[微基准](bench/README.md)和[六场景离线包](acceptance/README.md#六场景离线包)各自核对来源和执行结果。

### 仍开放的割接条件

| 项目 | 尚待取得的证据 |
|---|---|
| M3 | [连续提交](acceptance/s6/README.md#连续提交与超限复现)中曾出现超过两个刷新周期的输出延迟，仍需定位并验证消除。 |
| M5 | [六场景中档联合验收](acceptance/README.md#六场景中档联合验收)与发布档需要同版本、完整同批记录。关注首次进入后续分区的卡顿。单场景成绩、离线准备成功和 CI 回归各自记录。 |
| M1 | 缺少 12 月 9 日 200 行原始回包与 token 账本，保留现行记录。 |
| M6 | 物理机复验暂缓。独立运行器上的签名与回滚凭据不能认定为该项通过。正式发布需要受控签发与接收端验签。 |

[早期演进和历次测量记录](https://github.com/ZC-yycc/XGameEngine/blob/5999f028b578facf2f90500ec2324182918f0021/xgc/CUTOVER.md)按产生时的代码版本查阅。
