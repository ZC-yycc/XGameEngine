# XGC 阶段状态

> **体裁为状态台账。** 优先级见[差距分析](Docs/差距分析.md)，验收依据见[割接记录](xgc/CUTOVER.md)，使用说明见[根目录指南](README.md)。

## 整体路线图

### 2026-12-28 原生工作区

- [x] [XGC 一键构建、源码项目准备与 Windows 交付](README.md)
- [x] [XGame 四个原生场景与两个原生行为](xgc/examples/behaviors-plugin/README.md)
- [x] [移除旧工作区、转换工具、过期插件入口及构建时的历史检出依赖](Docs/决策记录.md#产品切换)
- [x] [原生项目与整包回放](xgc/acceptance/m6-samples/README.md)
- [x] [两个签名包的隔离发布、增量更新、进程中断与回滚](xgc/acceptance/m6-real/README.md)

### 验收状态

- [x] [M1 Agent 执行与回放](xgc/acceptance/m1/README.md)
- [x] [M2 三关项目与固定步验收工具](xgc/acceptance/m2-course/README.md)
- [x] [M3 预制体写回](xgc/acceptance/m3-apply/README.md)与[实窗编辑](xgc/acceptance/m3-mouse/README.md)
- [x] [M4 脚本绑定](Docs/脚本API.md)与[装载失败回滚](xgc/acceptance/m4-scene-failure/README.md)
- [x] [M5 同机微基准](xgc/bench/README.md)与[六场景联合验收工具](xgc/acceptance/README.md#六场景中档联合验收)
- [ ] [M3 显示延迟、M5 同批与发布档验收](xgc/CUTOVER.md#仍开放的割接条件)
- [ ] [M1 历史材料与第二台物理机复验，暂缓](Docs/差距分析.md)

早期阶段详见 [2026-12-28 首次切换时的原始台账](https://github.com/ZC-yycc/XGameEngine/blob/5999f028b578facf2f90500ec2324182918f0021/ROADMAP.md)。
