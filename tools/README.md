# 构建与检查工具

> **体裁为工具索引。** 下表给出仓库级脚本的职责与输出。命令见[开发指南](../AGENTS.md#常用命令)，引擎运行流程见 [FLOW](../FLOW.md)。

| 工作 | 从哪里查 | 可能写入 |
|---|---|---|
| 双击构建、准备源码项目 | [入口](../一键构建.cmd) → [构建参数和工具链](build-release.ps1) → [项目准备、回放与目录切换](release.ps1) | `xgc/target/`、未签发构建的 `build-release.log`、`dist/` 或[本机项目文件](../projects/README.md) |
| 体检与门禁 | [文档链接](check-docs.ps1)、[架构检查](check-no-compat.ps1)、[原生工作区检查](test-cutover.py) | 常规检查只读，架构基线只能下调 |
| 测试发布、搬迁和恢复 | [发布回归](test-release.ps1)、[产品 CI](../.github/workflows/ci.yml) | `tmp/xgc-release-test-*/` 中的测试副本 |
| 执行 Rust CI 测试 | [测试输出](test-ci.ps1)、[引擎 CI](../.github/workflows/xgc.yml) | Cargo 构建与测试产物 |
| 重新生成示例提示音 | [音频脚本](gen-beep-wav.ps1) | 默认覆盖项目中的 Beep.wav，浏览项目无需运行 |

## 找到正确的输出

- [玩家独立导出](../xgc/docs/user-guide.md#导出-windows-独立游戏)在目标目录生成游戏程序和运行包。工具包里的 `xgc-game.exe` 是导出模板，使用导出目录内带游戏名称的程序启动。

- 发布成功后使用 `dist/XGC/`。查看 `release.json` 了解本次构建的文件摘要、插件和回放结果。签发的包另有 `package.sig`。
- 再次构建可产生 `XGC.previous/` 和 `XGC-<发布标识>/`。失败留下的 `.stage-*/` 只供排查。切换和中断恢复见[发布逻辑](release.ps1)。
- `.xgc-release.lock`、`.xgc-pack.lock`、`.xgc-project.lock` 分别用于发布、打包和项目写入。不能仅凭文件存在判断操作仍在进行。
- `tmp/`、`outputs/` 和 `xgc/tmp/` 可存放本机试验、截图或报告。复查指定任务时只打开对应输出目录。

M1 试验工具位于 [xgc/tools/m1](../xgc/tools/m1)。它们与[验收题面](../xgc/acceptance/m1/README.md)配套使用。

## 同机验证互斥

遵守[并行开发约定](../AGENTS.md#引擎核心与编辑器并行开发)。各树独用 `xgc/target`、`dist/`、`tmp/`、`outputs/`、项目副本、插件、授权和日志。检查 `CARGO_TARGET_DIR`、`XGC_*_EXE`、导出与夹具路径。一键构建显式选择本树目录，不共用可写工程或程序。

实窗、回放仅为受测进程设置本树临时 `LOCALAPPDATA`，非 Windows 同时隔离 `XDG_STATE_HOME` 和 `XDG_DATA_HOME`。完成后恢复环境，禁止写正式配置和原工程。

轻量构建和 CPU 测试可以并行。GPU、实窗、鼠标与独占设备测试串行。正式性能、内存与上屏采集独占整机，另一线暂停构建、测试和其他高负载任务，可继续编辑代码。受争用污染的样本作废。

两个 Goal 在同一仓库的关联工作树中运行耗资源命令时，使用下面的 PowerShell 7 函数。共享路径从 Git 公共目录推导，唯一共写位置为主工作树忽略的 `outputs/XGC-GoalLocks/`。先取负载锁再取窗口锁，打开失败就退出本次尝试，稍后重试。锁由文件句柄持有，进程退出自动释放，不能按文件是否存在判断占用或删除文件抢占。没有使用该函数的进程不会被拦截，测量前仍须检查整机负载。不同 clone、机器或受限目录无法共用锁时，先约定独占时段或换验收机。

```powershell
function Invoke-XgcGoalCheck {
    param(
        [Parameter(Mandatory)][ValidateSet('Cpu','Window','Measure')][string]$Mode,
        [Parameter(Mandatory)][scriptblock]$Action
    )
    $common = git rev-parse --path-format=absolute --git-common-dir
    if ($LASTEXITCODE -ne 0 -or !$common) { throw '无法确认共享 Git 目录' }
    $dir = Join-Path (Split-Path -Parent $common) 'outputs/XGC-GoalLocks'
    [void][IO.Directory]::CreateDirectory($dir)
    $share = if ($Mode -eq 'Measure') { [IO.FileShare]::None } else { [IO.FileShare]::Read }
    $loadLock = $windowLock = $null
    try {
        $loadLock = [IO.File]::Open((Join-Path $dir 'load.lock'), 'OpenOrCreate', 'Read', $share)
        if ($Mode -ne 'Cpu') {
            $windowLock = [IO.File]::Open((Join-Path $dir 'window.lock'), 'OpenOrCreate', 'Read', 'None')
        }
        & $Action
    } finally {
        if ($windowLock) { $windowLock.Dispose() }
        if ($loadLock) { $loadLock.Dispose() }
    }
}
```

在自己的树内用 `Invoke-XgcGoalCheck Cpu { cargo check --manifest-path xgc/Cargo.toml --locked --workspace --all-targets; if ($LASTEXITCODE) { throw 'cargo check 失败' } }` 包住普通构建。包含 GPU 的全量测试、实窗和自动输入选 `Window`，正式采集选 `Measure`。一次验证选最严格的模式并等待所有子进程退出，不嵌套、不启动脱离锁的后台测量，逐条检查退出码。发现路径或权限错误先修正环境，不能当成另一方占用或验收通过。
