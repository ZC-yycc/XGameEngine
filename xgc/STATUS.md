# XGC 工作区状态

[主线工作区](Cargo.toml)包含 16 个 crate。原生项目和游戏包由同一套宿主执行。插件使用[独立的行为库](examples/behaviors-plugin/README.md)，由启动者显式授权。编辑器、播放器和 CLI 随 [Windows 构建](../README.md) 一起交付。

- [阶段状态](../ROADMAP.md)与[现行优先级](../Docs/差距分析.md)
- [项目格式和命令](docs/reference.md)与[工程约定](AGENTS.md)
- [割接验收记录](CUTOVER.md)与[验收入口](acceptance/README.md)

历史快照包含不同程序与测试数据，保存在[首次切换时的记录](https://github.com/ZC-yycc/XGameEngine/blob/5999f028b578facf2f90500ec2324182918f0021/xgc/STATUS.md)。
