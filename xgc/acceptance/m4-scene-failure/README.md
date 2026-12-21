# M4 场景装载失败回滚回归

这条回归直接让场景来源返回错误，验证帧末切场景请求不会拆掉当前世界。旧场景路径、实体键、变换、脚本数量和场景代际都保持不变，下一帧脚本仍可运行。

## 红绿证据

临时把 `xgc-host/src/scene.rs` 的装载错误改为默认空世界后，用例先红，退出码为 101。恢复正式实现后同一命令两项用例全绿，退出码为 0。

- [旧实现红证据](evidence/red-before.log)
- [正式实现绿证据](evidence/green-after.log)

```powershell
cargo test --manifest-path xgc/Cargo.toml --locked --offline -p xgc-host --test scene_switch -- --test-threads=1
```

测试入口为 `failed_scene_load_keeps_previous_world_and_runtime_alive`。它覆盖 Lua 请求、宿主帧末结算、装载器错误和下一帧存活检查。
