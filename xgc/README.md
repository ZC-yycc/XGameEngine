# XGame Core（XGC）

> **体裁为工作区指南。** 本页用于定位 Rust 工程和验证入口。目录分工见[仓库索引](../Docs/README.md)，实现路径见[任务表](AGENTS.md#按任务查源码)。

[一键构建](../README.md)会生成编辑器、独立播放器、CLI、XGame 项目副本和可运行的游戏包。编辑项目源码前，在仓库根目录执行 `.\一键构建.cmd -PrepareProject`。行为插件的构建和授权见[示例说明](examples/behaviors-plugin/README.md)。

| 任务 | 入口 |
|---|---|
| 配置 Windows 环境、启动编辑器和播放器 | [用户指南](docs/user-guide.md) |
| 查询 CLI、MCP、JSON-RPC 与文件格式 | [参考手册](docs/reference.md) |
| 按任务查源码、依赖规则和回归 | [开发约定](AGENTS.md)、[模块索引](docs/modules) |
| 核对三关游戏、打包和回滚 | [远岸接力](acceptance/m2-course/README.md)、[LanternHarbor](acceptance/m6-real/README.md) |
| 查询验收范围与待办事项 | [验收说明](acceptance/README.md)、[差距与优先级](../Docs/差距分析.md) |

## 开发自检

以下命令在 `xgc/` 目录运行。开发机的依赖已经缓存时可附加 `--offline`。GPU 测试应串行运行。

```powershell
$env:RUST_TEST_THREADS = '1'
cargo check --locked --workspace --all-targets
cargo fmt --all --check
cargo clippy --locked --workspace --all-targets -- -D warnings
cargo run --locked -q -p xgc-xtask -- check
cargo test --locked --workspace --all-targets
```

[工作区清单](Cargo.toml)登记引擎与工具。[原生行为插件](examples/behaviors-plugin/Cargo.toml)独立锁定依赖，开发时还需单独验证它的 DLL 和回放。
