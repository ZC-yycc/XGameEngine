# BehaviorsDemo 原生插件样例

这是一个独立构建的 Windows MSVC Rust DLL。它用 `xgc_plugin_descriptor_v1` 导出 Spinner 和 Bobber，对照旧引擎的 `BehaviorsDemo`。它不是旧 DLL 的装载适配器，也还没有接入 XGC 项目、编辑器或游戏包。

[作者描述](plugin.json)是组件 ID、字段顺序、默认值、范围和钩子访问声明的唯一来源。[构建脚本](build.rs)据此生成 DLL 使用的回调号、字段槽、钩子掩码和描述摘要。[回放器](examples/replay.rs)解析同一份描述，用共享的项目组件目录生成反射和 World 工厂。回调参数由实际 World 列读取，输出通过 World 编辑命令提交，验证失败不会改写状态。摘要只证实 DLL 与描述文件匹配，不证明 DLL 可信。

## 构建与回放

在仓库根目录用 Windows MSVC Cargo 执行。只把本机此次生成的 DLL 传给回放器。回放器使用该 DLL 的绝对路径，依赖库只搜索系统目录，进程结束前不卸载它。

```powershell
$sample = 'xgc/examples/behaviors-plugin'
cargo build --manifest-path "$sample/Cargo.toml" --release --locked --offline --jobs 1
cargo run --manifest-path "$sample/Cargo.toml" --example replay --release --locked --offline --jobs 1 -- "$sample/target/release/xgc_behaviors_demo.dll" "$sample/plugin.json"
```

[旧引擎检查点](fixtures/old-checkpoints.json)来自使用同构建旧 DLL 的实际 `--headless --frames N --dump-scene`，输入入口是从旧项目提取的 `Scenes/components.ron`。记录实体 2（RustSpinner）与 3（RustBobber）装载后的初值，以及固定步 1、30、60、90、120、150、300 的结果。回放从这些初值运行 300 步，逐检查点核对 Spinner 局部 YXZ 四元数（容许同姿态反号）与 Bobber 世界位置，核对 Bobber 的起始和销毁日志，并两次比较全部 301 个世界摘要。另用反射命令覆盖字段，验证负转速、非零 X/Z 欧拉角、世界 X/Z 移动后不被覆盖，以及同一实体重新挂载后重新取初始高度。

夹具的两个实体是根节点，世界位置等于局部位置。项目装载授权、父链世界位移回写、调度生命周期、迁移映射和游戏包验收见[割接记录](../../CUTOVER.md)，不由样例回放替代。
