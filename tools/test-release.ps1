#Requires -Version 5.1
# 轻量回归只在临时目录操作。-Release 仅用于本次可信构建产物，另外核对搬迁后的真实回放。
[CmdletBinding()]
param([string]$Release)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$command = Join-Path $root '一键构建.cmd'
$body = [IO.File]::ReadAllText($command)
if ($body -match '[^\x00-\x7f]' -or $body -notmatch 'exit /b %EXITCODE%') {
    throw '一键构建入口必须用 ASCII 且原样传回构建失败。'
}
. (Join-Path $PSScriptRoot 'release.ps1')

function Expect-XgcFailure([scriptblock]$Action, [string]$Pattern) {
    try { & $Action | Out-Null }
    catch {
        if ($_.Exception.Message -notmatch $Pattern) { throw }
        return
    }
    throw "预期拒绝：$Pattern"
}

$test = Join-Path $root ('tmp\xgc-release-test-' + [guid]::NewGuid().ToString('N'))
$project = Join-Path $test '源 工程'
$dist = Join-Path $test 'dist'
[void][IO.Directory]::CreateDirectory($project)
[void][IO.Directory]::CreateDirectory($dist)
# 模拟中文 Windows 双击构建。Rust 向管道写 UTF-8 和单字节 LF，“轴”的末字节被
# 当成 GBK 前导字节时会连同换行一起解码，导致 Destroy 拼在 Start 行末。
& {
    $probe = Join-Path $project '回放输出.ps1'
    [IO.File]::WriteAllText($probe, @'
$out = [Text.Encoding]::UTF8.GetBytes("pack: 44 个文件`n")
$err = [Text.Encoding]::UTF8.GetBytes("native: behaviors.bobber entity=9 hook=Start Bobber 已接管这个实体的 Y 轴`nnative: behaviors.bobber entity=9 hook=Destroy Bobber 交还了这个实体`n")
[Console]::OpenStandardOutput().Write($out, 0, $out.Length)
[Console]::OpenStandardError().Write($err, 0, $err.Length)
exit [int]$args[0]
'@, [Text.UTF8Encoding]::new($true))
    $options = @('-NoProfile', '-NonInteractive', '-ExecutionPolicy', 'Bypass', '-File', $probe)
    $encoding = [Console]::OutputEncoding
    $saved = $global:LASTEXITCODE
    try {
        [Console]::OutputEncoding = [Text.Encoding]::GetEncoding(936)
        $text = Invoke-Xgc 'powershell.exe' ($options + '0') 6>$null
        if ($text -cnotmatch '(?m)^native: behaviors\.bobber entity=9 hook=Destroy Bobber 交还了这个实体\r?$') {
            throw '中文代码页下未保留独立的 Destroy 钩子行。'
        }
        if ($text -cnotmatch '(?m)^pack: 44 个文件\r?$' -or
            $text -cnotmatch '(?m)^native: behaviors\.bobber entity=9 hook=Start Bobber 已接管这个实体的 Y 轴\r?$') {
            throw '未按 UTF-8 读取标准输出和标准错误。'
        }
        if ([Console]::OutputEncoding.CodePage -ne 936) { throw '回放后控制台编码改变。' }
        Expect-XgcFailure { Invoke-Xgc 'powershell.exe' ($options + '37') 6>$null } '退出码 37'
        if ([Console]::OutputEncoding.CodePage -ne 936) { throw '回放失败后控制台编码改变。' }
    } finally {
        [Console]::OutputEncoding = $encoding
        $global:LASTEXITCODE = $saved
    }
}
# 模拟探测 MSVC 时其他程序返回 0，防止把失败吞掉后误发上次的产物。
& {
    $cargo = Join-Path $test 'cargo.cmd'
    $target = Join-Path $test 'target'
    [IO.File]::WriteAllLines($cargo, [string[]]@('@echo off', 'exit /b 37'))
    function Enable-XgcMsvc { & $env:ComSpec /d /c 'exit 0'; return $false }
    $saved = $global:LASTEXITCODE
    try { Expect-XgcFailure { Build-XgcTargets 'Cargo.toml' @('xgc-cli') $cargo $target -Offline } 'Cargo.*37' }
    finally { $global:LASTEXITCODE = $saved }
}
# 由 pwsh 启动的 Windows PowerShell 可能无法自动加载 Get-FileHash。
& {
    function Get-FileHash { throw '没有可用的 Get-FileHash。' }
    $abc = Join-Path $test 'abc'
    [IO.File]::WriteAllText($abc, 'abc')
    if ((Get-XgcHash $abc) -cne 'ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad') {
        throw 'SHA-256 校验错误。'
    }
}
$library = Join-Path $test 'demo.dll'
$metadata = Join-Path $test 'plugin.json'
$manifest = Join-Path $project 'project.xgc'
$files = Join-Path $project 'files.txt'
[IO.File]::WriteAllText($library, 'library-A')
[IO.File]::WriteAllText($metadata, 'plugin-A')
[IO.File]::WriteAllText((Join-Path $project 'project.xgc.in'), @"
(
    name: "初始项目",
    native_plugins: [
        (
            metadata: "Plugins/behaviors.json",
            library: "Plugins/behaviors.dll",
            metadata_sha256: "@METADATA_SHA256@",
            library_sha256: "@LIBRARY_SHA256@",
        ),
    ],
)
"@)
[IO.File]::WriteAllText((Join-Path $project 'input.ron'), 'test')
[IO.File]::WriteAllText((Join-Path $project 'locales.ron'), '{}')
[IO.File]::WriteAllLines($files, [string[]]@('input.ron', 'locales.ron'))
[IO.File]::WriteAllText((Join-Path $project 'private.log'), 'not for release')
$sample = Join-Path $test 'sample'
$trust = Initialize-XgcProject $project $sample $library $metadata
if ((Test-Path -LiteralPath $manifest) -or (Test-Path -LiteralPath (Join-Path $sample 'private.log')) -or
    !(Test-Path -LiteralPath (Join-Path $sample 'input.ron')) -or
    [IO.File]::ReadAllText((Join-Path $sample 'locales.ron')) -cne '{}' -or
    $trust -cne ((Get-XgcHash $library) + ':' + (Get-XgcHash $metadata))) { throw '首次物化或清单复制异常。' }
[IO.File]::WriteAllText($files, '../demo.dll')
Expect-XgcFailure { Initialize-XgcProject $project (Join-Path $test 'bad') $library $metadata } '清单'
[IO.File]::WriteAllText($files, 'input.ron')

$null = Initialize-XgcProject $project $project $library $metadata
[IO.File]::WriteAllText($manifest, [IO.File]::ReadAllText($manifest).Replace('初始项目', '作者修改'))
[IO.File]::WriteAllText($library, 'library-B')
$trust = Initialize-XgcProject $project $project $library $metadata
$text = [IO.File]::ReadAllText($manifest)
if (!$text.Contains('作者修改') -or !$text.Contains((Get-XgcHash $library)) -or $text.Contains('@LIBRARY')) {
    throw '更新插件时清单作者字段必须保留。'
}
$copy = Join-Path $test 'copy'
$null = Initialize-XgcProject $project $copy $library $metadata
if ([IO.File]::ReadAllText((Join-Path $copy 'project.xgc')) -cne $text) { throw '发包读取了过期模板。' }
[IO.File]::WriteAllText((Join-Path $project 'Plugins/behaviors.dll'), 'external')
Expect-XgcFailure { Initialize-XgcProject $project $project $library $metadata } '修改'
if ([IO.File]::ReadAllText($manifest) -cne $text) { throw '插件冲突不应改写清单。' }

function New-TestStage {
    $id = [guid]::NewGuid().ToString('N')
    $dir = Join-Path $dist ".stage-$id"
    [void][IO.Directory]::CreateDirectory($dir)
    foreach ($name in @('xgc.exe','xgc-player.exe','xgc-editor.exe','Open-Editor.cmd','Play-XGame.cmd','README.txt',
                         'projects/XGame/project.xgc','projects/XGame/Plugins/behaviors.dll',
                         'projects/XGame/Plugins/behaviors.json','package/cook.json')) {
        $dest = Join-Path $dir $name
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest))
        [IO.File]::WriteAllText($dest, $name)
    }
    Write-XgcReceipt $dir $id $trust '' '0123456789abcdef'
    $record = Read-XgcReceipt $dir
    if ($record.files.'xgc.exe' -cne (Get-XgcHash (Join-Path $dir 'xgc.exe'))) { throw '缺少发布文件摘要。' }
    return $dir
}
$prior = Join-Path $dist 'unrelated.txt'
[IO.File]::WriteAllText($prior, 'keep')
$live = Join-Path $dist 'XGC'
$previous = Join-Path $dist 'XGC.previous'
$stage = New-TestStage
Publish-XgcRelease $dist $stage
$original = Get-XgcHash (Join-Path $live 'release.json')
[IO.Directory]::Move($live, $previous)
Restore-XgcRelease $dist
if ((Get-XgcHash (Join-Path $live 'release.json')) -cne $original) { throw '未恢复中断的上次发布。' }
Publish-XgcRelease $dist (New-TestStage)
if ((Get-XgcHash (Join-Path $previous 'release.json')) -cne $original -or
    [IO.File]::ReadAllText($prior) -cne 'keep') { throw '旧输出未保留。' }
Publish-XgcRelease $dist (New-TestStage)
$other = Join-Path $test 'other'
[void][IO.Directory]::CreateDirectory((Join-Path $other 'XGC'))
Expect-XgcFailure { Restore-XgcRelease $other } '归属'
# 只返回哈希却没有运行游戏原生行为时，三种入口即使完全相同也不能通过。
& {
    function Invoke-Xgc { 'xgc-player: frames=300 entities=4 scripts=1 hash=0123456789abcdef' }
    Expect-XgcFailure { Test-XgcGameReplay $live $trust '' } '原生行为'
    Expect-XgcFailure { Test-XgcReplay $live $trust '' } '编辑器'
}
Write-Host 'XGC 发布脚本回归通过。'

if ($Release) {
    $dir = (Resolve-Path -LiteralPath $Release).Path
    $receipt = Read-XgcReceipt $dir
    $relocated = Join-Path $test '移动 Release'
    Copy-Item -LiteralPath $dir -Destination $relocated -Recurse
    foreach ($item in $receipt.files.PSObject.Properties) {
        if ($item.Value -cne (Get-XgcHash (Join-Path $relocated $item.Name))) { throw "搬迁后文件改变：$($item.Name)" }
    }
    $binaries = Join-Path $root 'xgc\target\release'
    foreach ($file in @('xgc-editor.exe', 'xgc-player.exe', 'xgc.exe')) {
        if ((Get-XgcHash (Join-Path $binaries $file)) -cne (Get-XgcHash (Join-Path $relocated $file))) {
            throw "非本次本机构建输出：$file"
        }
    }
    $trust = (Get-XgcHash (Join-Path $binaries 'xgc_behaviors_demo.dll')) + ':' +
        (Get-XgcHash (Join-Path $root 'xgc/examples/behaviors-plugin/plugin.json'))
    if ($receipt.plugin_trust -cne $trust) { throw '本机插件与发布凭据不一致。' }
    $actual = Test-XgcReplay $relocated $trust $receipt.publisher
    if ($actual -cne $receipt.state_hash) { throw '搬迁后回放结果改变。' }
    Write-Host "原生项目和独立包搬迁回放均通过，hash=$actual"
}
