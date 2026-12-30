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
& {
    # 带空格的缓存目录也必须作为单个 Rust 参数传递，不能污染后续编译。
    $encoded = $env:CARGO_ENCODED_RUSTFLAGS
    $homePath = $env:CARGO_HOME
    $saved = $global:LASTEXITCODE
    try {
        $env:CARGO_ENCODED_RUSTFLAGS = '-Cdebuginfo=0'
        $env:CARGO_HOME = Join-Path $test 'cargo cache'
        function Test-XgcCompilerOptions {
            $flags = $env:CARGO_ENCODED_RUSTFLAGS.Split([char]31)
            if ($flags -cnotcontains '-Ctarget-feature=+crt-static') { throw '发布编译未启用静态运行库。' }
            if ($flags -cnotcontains '-Cdebuginfo=0' -or
                $flags -cnotcontains "--remap-path-prefix=$root=/xgc" -or
                $flags -cnotcontains "--remap-path-prefix=$env:CARGO_HOME=/cargo") {
                throw '发布编译仍会携带本机路径。'
            }
            $global:LASTEXITCODE = 0
        }
        Build-XgcTargets 'Cargo.toml' @('xgc-player') 'Test-XgcCompilerOptions' (Join-Path $test 'target')
        if ($env:CARGO_ENCODED_RUSTFLAGS -cne '-Cdebuginfo=0') { throw '未恢复构建参数。' }
    } finally {
        $env:CARGO_ENCODED_RUSTFLAGS = $encoded
        $env:CARGO_HOME = $homePath
        $global:LASTEXITCODE = $saved
    }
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
[IO.File]::WriteAllText((Join-Path $project 'export.windows.json'), '{}')
[IO.File]::WriteAllText((Join-Path $project 'PROJECT-LICENSES.txt'), 'sample')
[IO.File]::WriteAllLines($files, [string[]]@('input.ron', 'locales.ron', 'export.windows.json', 'PROJECT-LICENSES.txt'))
[IO.File]::WriteAllText((Join-Path $project 'private.log'), 'not for release')
$sample = Join-Path $test 'sample'
$trust = Initialize-XgcProject $project $sample $library $metadata
if ((Test-Path -LiteralPath $manifest) -or (Test-Path -LiteralPath (Join-Path $sample 'private.log')) -or
    !(Test-Path -LiteralPath (Join-Path $sample 'input.ron')) -or
    [IO.File]::ReadAllText((Join-Path $sample 'locales.ron')) -cne '{}' -or
    [IO.File]::ReadAllText((Join-Path $sample 'export.windows.json')) -cne '{}' -or
    [IO.File]::ReadAllText((Join-Path $sample 'PROJECT-LICENSES.txt')) -cne 'sample' -or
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
    foreach ($name in @('xgc.exe','xgc-player.exe','xgc-game.exe','xgc-editor.exe','Open-Editor.cmd','Play-XGame.cmd','README.txt',
                         'projects/XGame/project.xgc','projects/XGame/Plugins/behaviors.dll',
                         'projects/XGame/Plugins/behaviors.json','package/cook.json')) {
        $dest = Join-Path $dir $name
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest))
        [IO.File]::WriteAllText($dest, $name)
    }
    Write-XgcReceipt $dir $id $trust '' '0123456789abcdef'
    $record = Read-XgcReceipt $dir
    if ($record.files.'xgc-game.exe' -cne (Get-XgcHash (Join-Path $dir 'xgc-game.exe'))) { throw '缺少玩家导出模板摘要。' }
    if ($record.files.'xgc.exe' -cne (Get-XgcHash (Join-Path $dir 'xgc.exe'))) { throw '缺少发布文件摘要。' }
    return $dir
}
$prior = Join-Path $dist 'unrelated.txt'
[IO.File]::WriteAllText($prior, 'keep')
$live = Join-Path $dist 'XGC'
$previous = Join-Path $dist 'XGC.previous'
$compiled = Join-Path $test 'compiler-output'
[void][IO.Directory]::CreateDirectory($compiled)
foreach ($name in @('xgc.exe','xgc-editor.exe','xgc-player.exe','xgc-game.exe')) {
    [IO.File]::WriteAllText((Join-Path $compiled $name), $name)
}
$stage = New-TestStage
Publish-XgcRelease $dist $stage $compiled
$original = Get-XgcHash (Join-Path $live 'release.json')
# 即使暂存副本与根据该副本写出的回执一致，也不能用它替换正确的上一版。
foreach ($rewrite in @($true, $false)) {
    $fault = New-TestStage
    $id = (Read-XgcReceipt $fault).release_id
    [IO.File]::WriteAllText((Join-Path $fault 'xgc-editor.exe'), 'xgc-editor.exd')
    if ($rewrite) { Write-XgcReceipt $fault $id $trust '' '0123456789abcdef' }
    Expect-XgcFailure { Publish-XgcRelease $dist $fault $compiled } 'xgc-editor\.exe'
    if ((Get-XgcHash (Join-Path $live 'release.json')) -cne $original -or
        (Test-Path -LiteralPath $previous)) { throw '应用程序变动时不得切换工具包。' }
}
[IO.Directory]::Move($live, $previous)
Restore-XgcRelease $dist
if ((Get-XgcHash (Join-Path $live 'release.json')) -cne $original) { throw '未恢复中断的上次发布。' }
Publish-XgcRelease $dist (New-TestStage) $compiled
if ((Get-XgcHash (Join-Path $previous 'release.json')) -cne $original -or
    [IO.File]::ReadAllText($prior) -cne 'keep') { throw '旧输出未保留。' }
Publish-XgcRelease $dist (New-TestStage) $compiled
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
    $notice = [IO.File]::ReadAllText((Join-Path $root 'xgc/crates/xgc-render/fonts/OFL.txt'))
    if (!$notice.Contains('XGC UI Fallback') -or
        ![IO.File]::ReadAllText((Join-Path $dir 'README.txt')).Contains($notice)) {
        throw '工具包缺少回退字体的完整许可。'
    }
    $standalone = Join-Path (Split-Path -Parent $dir) 'Games\XGame-Windows'
    if ([IO.Directory]::GetFileSystemEntries($standalone).Length -ne 2 -or
        ![IO.File]::Exists((Join-Path $standalone 'XGame.exe')) -or
        ![IO.File]::Exists((Join-Path $standalone 'XGame.xgpak'))) {
        throw '一键构建需要产出独立的两文件玩家版。'
    }
    if ($receipt.publisher) {
        $null = Invoke-Xgc (Join-Path $dir 'xgc.exe') @('verify-package',
            (Join-Path $standalone 'XGame.xgpak'), '--publisher', $receipt.publisher)
    }
    $relocated = Join-Path $test '移动 Release'
    Copy-Item -LiteralPath $dir -Destination $relocated -Recurse
    foreach ($item in $receipt.files.PSObject.Properties) {
        if ($item.Value -cne (Get-XgcHash (Join-Path $relocated $item.Name))) { throw "搬迁后文件改变：$($item.Name)" }
    }
    $binaries = Join-Path $root 'xgc\target\release'
    $template = [Text.Encoding]::UTF8.GetString([IO.File]::ReadAllBytes((Join-Path $relocated 'xgc-game.exe')))
    foreach ($prefix in @($root, $env:USERPROFILE, $env:CARGO_HOME)) {
        if ($prefix -and ($template.Contains($prefix) -or $template.Contains($prefix.Replace('\','/')))) {
            throw '独立游戏模板内仍有本机开发路径。'
        }
    }
    $template = $null
    # 导入名称为以 NUL 结束的 ASCII 字符串。验收机上已有 VC 运行库，单靠启动不能发现漏带依赖。
    foreach ($file in @('xgc-game.exe', 'projects/XGame/Plugins/behaviors.dll')) {
        $image = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes((Join-Path $relocated $file)))
        if ($image -match '(?i)(?:vcruntime|msvcp)\d+(?:_\d+)?d?\.dll\x00') {
            throw "玩家程序或示例插件仍依赖外部 VC 运行库：$file $($Matches[0].TrimEnd([char]0))"
        }
    }
    $image = $null
    foreach ($file in @('xgc-editor.exe', 'xgc-player.exe', 'xgc-game.exe', 'xgc.exe')) {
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
    # 完整工具包移走后仍应能导出玩家程序。先移出成品，再故意移走源工程中的依赖。
    $cli = Join-Path $relocated 'xgc.exe'
    $gameProject = Join-Path $relocated 'projects\XGame'
    $gameDir = Join-Path $test '玩家版 XGame'
    Expect-XgcFailure { Invoke-Xgc $cli @('export-game', $gameProject, $gameDir) } 'xgc\.exe 退出码 1$'
    if (Test-Path -LiteralPath $gameDir) { throw '缺少原生授权时不应发布游戏。' }
    $argsExport = @('export-game', $gameProject, $gameDir, '--trust-native-plugin', $trust)
    $exported = Invoke-Xgc $cli $argsExport
    $game = Join-Path $gameDir 'XGame.exe'
    $identity = Get-XgcHash $game
    $pak = Join-Path $gameDir 'XGame.xgpak'
    $pakHash = Get-XgcHash $pak
    if ([IO.Directory]::GetFileSystemEntries($gameDir).Length -ne 2) { throw '玩家目录只能有 EXE 和资源包。' }
    if ($exported -cnotmatch '(?m)^package=([a-f0-9]{64})\r?$') { throw '缺少本次导出的包摘要。' }
    $package = $Matches[1]
    [IO.File]::Move((Join-Path $gameProject 'Resources\Fox.bin'), (Join-Path $test 'missing.bin'))
    Expect-XgcFailure { Invoke-Xgc $cli $argsExport } '退出码'
    if ((Get-XgcHash $game) -cne $identity -or (Get-XgcHash $pak) -cne $pakHash) { throw '导出失败替换了旧版游戏。' }
    $moved = Join-Path $test '移走后的游戏'
    [IO.Directory]::Move($gameDir, $moved)
    # 同一原生场景须与开发包一致。隔离临时目录，确认 DLL 映射释放后没有残留。
    $temp = Join-Path $test 'plugin-work'
    [void][IO.Directory]::CreateDirectory($temp)
    $oldTmp, $oldTemp = $env:TMP, $env:TEMP
    try {
        $env:TMP = $env:TEMP = $temp
        $play = Invoke-Xgc (Join-Path $relocated 'xgc-player.exe') @(
            (Join-Path $moved 'XGame.xgpak'), '300', '--scene', 'scenes/components.json',
            '--trust-native-plugin', $trust)
        if ($play -cnotmatch "(?m)^xgc-player: frames=300 .* hash=$actual\r?$") {
            throw '单文件包中的原生场景回放结果有差异。'
        }
        $limit = [DateTime]::UtcNow.AddSeconds(5)
        while ([IO.Directory]::GetDirectories($temp, 'xgc-plugin-*').Length) {
            if ([DateTime]::UtcNow -ge $limit) { throw '退出后仍有原生插件临时文件。' }
            Start-Sleep -Milliseconds 50
        }
    } finally {
        $env:TMP, $env:TEMP = $oldTmp, $oldTemp
    }
    # PS 5.1 直接调用无控制台的图形程序可能在它完成之前返回。
    $log = Join-Path $test 'verify.txt'
    $proc = Start-Process -FilePath (Join-Path $moved 'XGame.exe') -ArgumentList '--verify' -WorkingDirectory $test -WindowStyle Hidden -PassThru -Wait -RedirectStandardOutput $log -RedirectStandardError (Join-Path $test 'verify-errors.txt')
    if ($proc.ExitCode -ne 0 -or [IO.File]::ReadAllText($log) -cnotmatch "(?m)^verified $package [0-9a-f]{16}\r?$") {
        throw "玩家目录搬迁启动复验失败，请检查 $log 和 verify-errors.txt。"
    }
    if ([IO.Directory]::GetFileSystemEntries($moved).Length -ne 2 -or
        (Get-XgcHash (Join-Path $moved 'XGame.xgpak')) -cne $pakHash -or
        (Get-XgcHash (Join-Path $moved 'XGame.exe')) -cne $identity) { throw '游戏运行改写了安装目录。' }
    Write-Host '玩家目录搬迁、依赖失败保护和启动复验通过。'
}
