#Requires -Version 5.1
# 构建和搬迁验收共用相同的授权、回放、项目落盘和目录交换逻辑。

$script:XgcPrograms = @('xgc.exe','xgc-editor.exe','xgc-player.exe','xgc-game.exe')

function Build-XgcTargets([string]$Manifest, [string[]]$Packages, [string]$Cargo, [string]$Target, [switch]$Offline) {
    $options = @('build', '--release', '--locked', '--manifest-path', $Manifest, '--target-dir', $Target)
    foreach ($name in $Packages) { $options += @('-p', $name) }
    if ($Offline) { $options += '--offline' }
    Write-Host "cargo $options"
    # 诊断字符串与生成代码的 file!() 会携带作者路径。仅在发布编译期间映射，
    # 使用 Cargo 的参数分隔符保留含空格的目录。已有环境参数仍先传给编译器。
    $saved = $env:CARGO_ENCODED_RUSTFLAGS
    try {
        $flags = @()
        if ($saved) { $flags += $saved.Split([char]31) }
        elseif ($env:RUSTFLAGS) { $flags += $env:RUSTFLAGS.Trim() -split '\s+' }
        $repo = Split-Path -Parent $PSScriptRoot
        $cache = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { Join-Path $env:USERPROFILE '.cargo' }
        # 模板和示例 DLL 都随玩家目录搬迁，不能假定目标机装过 VC 可再发行组件。
        $flags += @('-Ctarget-feature=+crt-static',
                    "--remap-path-prefix=$env:USERPROFILE=/user", "--remap-path-prefix=$repo=/xgc",
                    "--remap-path-prefix=$Target=/target", "--remap-path-prefix=$cache=/cargo")
        $env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
        & $Cargo @options
        # 探测编译器等任意外部程序都会改写自动变量。失败时严禁继续使用 target 中的旧文件。
        $status = $LASTEXITCODE
    } finally { $env:CARGO_ENCODED_RUSTFLAGS = $saved }
    if ($status -ne 0) { throw "Cargo 构建失败，退出码 $status，清单 $Manifest" }
}

function Get-XgcHash([string]$Path) {
    # pwsh 启动的 powershell.exe 可能无法加载 Get-FileHash，直接流式读取大文件。
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        $stream = [IO.File]::OpenRead($Path)
        try { [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '').ToLowerInvariant() }
        finally { $stream.Dispose() }
    } finally { $sha.Dispose() }
}

function Assert-XgcPath([string]$Path) {
    # 不能经目录联接写入工程外，也不能把链接的目标内容当作发布输入。
    if (([IO.File]::GetAttributes($Path) -band [IO.FileAttributes]::ReparsePoint) -ne 0) {
        throw "发布路径不能是链接：$Path"
    }
}

function Copy-XgcContents([string]$Source, [string]$Destination) {
    $list = Join-Path $Source 'files.txt'
    Assert-XgcPath $list
    $files = [IO.File]::ReadAllLines($list, [Text.UTF8Encoding]::new($false, $true))
    if (!$files.Length) { throw "发布清单为空：$list" }
    foreach ($name in $files) {
        if ($name -cnotmatch '^(?:(?:Prefabs|Resources|Scripts|scenes)/[^\\:]+|(?:input|locales)\.ron|export\.windows\.json|PROJECT-LICENSES\.txt)$') {
            throw "发布清单路径无效：$name"
        }
        $path = $Source
        foreach ($part in $name.Split('/')) {
            if (!$part -or $part -match '[ .]$') { throw "发布清单路径无效：$name" }
            $path = Join-Path $path $part
            Assert-XgcPath $path
        }
        $dest = Join-Path $Destination $name
        [void][IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($dest))
        [IO.File]::Copy($path, $dest)
        if ((Get-XgcHash $path) -cne (Get-XgcHash $dest)) { throw "复制期间文件变化：$name" }
    }
}

function Install-XgcFile([string]$Temp, [string]$Path, [bool]$Replace) {
    if ($Replace) {
        # Windows PowerShell 5.1 会把 Replace 的空备份参数转换成空路径。
        $backup = $Temp + '.prior'
        [IO.File]::Replace($Temp, $Path, $backup)
        Remove-Item -LiteralPath $backup
    } else { [IO.File]::Move($Temp, $Path) }
}

function Initialize-XgcProject([string]$Source, [string]$Destination, [string]$Library, [string]$Metadata) {
    Assert-XgcPath $Source
    $editing = $Source -eq $Destination
    $lockPath = Join-Path $Source '.xgc-project.lock'
    if (Test-Path -LiteralPath $lockPath) { Assert-XgcPath $lockPath }
    # 与编辑器共享清单写锁，避免正在保存时按过期清单发包或刷掉作者的改动。
    $lock = [IO.File]::Open($lockPath, 'OpenOrCreate', 'ReadWrite', 'None')
    try {
        $manifest = Join-Path $Source 'project.xgc'
        $new = !(Test-Path -LiteralPath $manifest)
        if ($new) { $manifest += '.in' }
        Assert-XgcPath $manifest
        $utf8 = [Text.UTF8Encoding]::new($false, $true)
        $text = [IO.File]::ReadAllText($manifest, $utf8)
        $raw = $text
        $updates = [ordered]@{}
        $hashes = @()
        $pluginDir = Join-Path $Destination 'Plugins'
        if ($editing -and (Test-Path -LiteralPath $pluginDir)) { Assert-XgcPath $pluginDir }
        foreach ($type in @('library', 'metadata')) {
            $name = if ($type -eq 'library') { 'behaviors.dll' } else { 'behaviors.json' }
            $file = if ($type -eq 'library') { $Library } else { $Metadata }
            Assert-XgcPath $file
            $digest = Get-XgcHash $file
            $hashes += $digest
            $declaration = '(?m)^\s*' + $type + ':\s*"Plugins/' + [regex]::Escape($name) + '"\s*,?\s*$'
            $field = '(?m)^\s*' + $type + '_sha256:\s*"([a-f0-9]{64}|@[A-Z_0-9]+@)"\s*,?\s*$'
            $entries = [regex]::Matches($text, $field)
            if ([regex]::Matches($text, $declaration).Count -ne 1 -or $entries.Count -ne 1) {
                throw "项目插件声明不唯一或路径变化：$type"
            }
            $token = $entries[0].Groups[1]
            if (($new -and $token.Value -cne ('@' + $type.ToUpperInvariant() + '_SHA256@')) -or
                (!$new -and $token.Value -cnotmatch '^[0-9a-f]{64}$')) {
                throw "项目插件摘要字段无效：$type"
            }
            $text = $text.Remove($token.Index, $token.Length).Insert($token.Index, $digest)
            $target = Join-Path $pluginDir $name
            if ($editing -and (Test-Path -LiteralPath $target)) {
                Assert-XgcPath $target
                $prior = Get-XgcHash $target
                if ($prior -ceq $digest) { continue }
                if ($prior -cne $token.Value) { throw "插件已被外部修改，拒绝覆盖：$target" }
            }
            $updates[$target] = [IO.File]::ReadAllBytes($file)
        }
        if (!$editing) {
            if (Test-Path -LiteralPath $Destination) { throw "输出目录已存在：$Destination" }
            Copy-XgcContents $Source $Destination
        }
        [void][IO.Directory]::CreateDirectory($pluginDir)
        # 只在两个文件通过校验后才更新清单。中断时旧清单的摘要会阻止混合版本启动。
        foreach ($path in $updates.Keys) {
            $tmp = $path + '.tmp.' + [guid]::NewGuid().ToString('N')
            [IO.File]::WriteAllBytes($tmp, $updates[$path])
            $index = if ($path.EndsWith('.dll')) { 0 } else { 1 }
            if ((Get-XgcHash $tmp) -cne $hashes[$index]) { throw "插件复制校验失败：$tmp" }
            Install-XgcFile $tmp $path ([IO.File]::Exists($path))
        }
        if (!$editing -or $new -or $raw -cne $text) {
            $path = Join-Path $Destination 'project.xgc'
            $tmp = $path + '.tmp.' + [guid]::NewGuid().ToString('N')
            [IO.File]::WriteAllText($tmp, $text, $utf8)
            Install-XgcFile $tmp $path ($editing -and !$new)
        }
        return $hashes -join ':'
    } finally { $lock.Dispose() }
}

function Write-XgcReceipt([string]$Dir, [string]$Id, [string]$Trust, [string]$Publisher, [string]$Hash) {
    $names = $script:XgcPrograms + @('Open-Editor.cmd','Play-XGame.cmd','README.txt',
               'projects/XGame/project.xgc','projects/XGame/Plugins/behaviors.dll',
               'projects/XGame/Plugins/behaviors.json','package/cook.json')
    if ($Publisher) { $names += 'package.sig' }
    $files = [ordered]@{}
    foreach ($name in $names) { $files[$name] = Get-XgcHash (Join-Path $Dir $name) }
    $record = [ordered]@{
        files = $files
        product = 'XGC'; release_id = $Id; plugin_trust = $Trust; publisher = $Publisher
        scene = 'scenes/components.json'; frames = 300; state_hash = $Hash
    }
    [IO.File]::WriteAllText((Join-Path $Dir 'release.json'), ($record | ConvertTo-Json), [Text.UTF8Encoding]::new($false))
}

function Read-XgcReceipt([string]$Dir) {
    Assert-XgcPath $Dir
    $path = Join-Path $Dir 'release.json'
    if (![IO.File]::Exists($path)) { throw "无法确认发布目录归属：$Dir" }
    Assert-XgcPath $path
    $record = ConvertFrom-Json -InputObject ([IO.File]::ReadAllText($path))
    if ($record.product -cne 'XGC' -or $record.release_id -cnotmatch '^[0-9a-f]{32}$' -or
        $record.plugin_trust -cnotmatch '^[0-9a-f]{64}:[0-9a-f]{64}$' -or
        $record.publisher -cnotmatch '^(?:[0-9a-f]{64})?$' -or $record.state_hash -cnotmatch '^[0-9a-f]{16}$') {
        throw "无法确认发布目录归属：$Dir"
    }
    return $record
}

function Restore-XgcRelease([string]$Dist) {
    # 固定 previous 可在首次改名后进程被终止时被下一次构建找回。未知目录一概不移动。
    Assert-XgcPath $Dist
    $live = Join-Path $Dist 'XGC'
    $backup = Join-Path $Dist 'XGC.previous'
    if (Test-Path -LiteralPath $live) { $null = Read-XgcReceipt $live }
    if (Test-Path -LiteralPath $backup) {
        $null = Read-XgcReceipt $backup
        if (!(Test-Path -LiteralPath $live)) { [IO.Directory]::Move($backup, $live) }
    }
}

function Publish-XgcRelease([string]$Dist, [string]$Stage, [string]$Bin) {
    Restore-XgcRelease $Dist
    $record = Read-XgcReceipt $Stage
    if ($Stage -ne (Join-Path $Dist ('.stage-' + $record.release_id))) { throw '暂存路径与本次发布标识不符。' }
    # 暂存件若在回放期间改变，随后按它写的回执也会认可错误内容。换目录前从编译输出独立复读。
    foreach ($name in $script:XgcPrograms) {
        $source = Join-Path $Bin $name
        $copy = Join-Path $Stage $name
        Assert-XgcPath $source
        Assert-XgcPath $copy
        $expected = Get-XgcHash $source
        if ($record.files.$name -cne $expected -or (Get-XgcHash $copy) -cne $expected) {
            throw "发布前复核失败，编译输出、暂存程序和回执不一致：$name"
        }
    }
    $live = Join-Path $Dist 'XGC'
    $backup = Join-Path $Dist 'XGC.previous'
    if (Test-Path -LiteralPath $backup) {
        $prior = Read-XgcReceipt $backup
        [IO.Directory]::Move($backup, (Join-Path $Dist ('XGC-' + $prior.release_id)))
    }
    if (Test-Path -LiteralPath $live) { [IO.Directory]::Move($live, $backup) }
    try { [IO.Directory]::Move($Stage, $live) }
    catch { Restore-XgcRelease $Dist; throw }
}

function Invoke-Xgc([string]$Exe, [string[]]$Arguments) {
    # 只有退出码决定成功。PowerShell 5.1 会把发往 stderr 的正常插件消息提升为错误。
    $ErrorActionPreference = 'Continue'
    $global:LASTEXITCODE = -1
    # PowerShell 按控制台输出编码读取两个管道。Rust 固定写 UTF-8，按 GBK 解码
    # 会吞掉中文后的换行，导致下一条钩子记录无法按行核验。
    $encoding = [Console]::OutputEncoding
    try {
        [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
        $output = & $Exe @Arguments 2>&1
        $status = $LASTEXITCODE
    } finally {
        [Console]::OutputEncoding = $encoding
    }
    foreach ($line in $output) { Write-Host "$line" }
    if ($status -ne 0) { throw "$([IO.Path]::GetFileName($Exe)) 退出码 $status" }
    $output -join [Environment]::NewLine
}

function Test-XgcReplay([string]$Dir, [string]$Trust, [string]$Publisher) {
    $source = Join-Path $Dir 'projects\XGame'
    $null = Invoke-Xgc (Join-Path $Dir 'xgc.exe') @('check', $source)
    $editor = Invoke-Xgc (Join-Path $Dir 'xgc-editor.exe') @($source, '--headless', '--trust-native-plugin', $Trust)
    if ($editor -cnotmatch '(?m)^xgc-editor headless ') { throw '缺少编辑器无头打开记录。' }
    Test-XgcGameReplay $Dir $Trust $Publisher
}

function Test-XgcGameReplay([string]$Dir, [string]$Trust, [string]$Publisher) {
    $player = Join-Path $Dir 'xgc-player.exe'
    $cli = Join-Path $Dir 'xgc.exe'
    $source = Join-Path $Dir 'projects\XGame'
    $package = Join-Path $Dir 'package'
    $auth = @('--trust-native-plugin', $Trust)
    $proof = @()
    if ($Publisher) {
        $proof = @('--publisher', $Publisher, (Join-Path $Dir 'package.sig'))
        $null = Invoke-Xgc $cli (@('verify-package', $package) + $proof)
    }
    # 检验插件场景，不能只看默认入口。还要让独立播放器直接打开最终包。
    $options = @('300', '--scene', 'scenes/components.json') + $auth
    $rows = @(
        (Invoke-Xgc $player (@($source) + $options))
        (Invoke-Xgc $player (@($package) + $options + $proof))
        (Invoke-Xgc $cli (@('run-cooked', $package) + $options + $proof))
    )
    $baseline = $null
    foreach ($text in $rows) {
        $report = [regex]::Matches($text, '(?m)^(?:xgc-player|run-cooked): (frames=300 entities=[1-9]\d* scripts=\d+ hash=([a-f0-9]{16}))\r?$')
        if ($report.Count -ne 1) { throw '缺少独立回放结果。' }
        foreach ($event in @('Start','Destroy')) {
            if ([regex]::Matches($text, "(?m)^native: behaviors\.bobber entity=[1-9]\d* hook=$event ").Count -ne 1) {
                throw "未确认原生行为 $event 钩子执行一次。"
            }
        }
        if ($baseline -and $baseline -cne $report[0].Groups[1].Value) { throw '原生工程和发布包回放结果不同。' }
        $baseline = $report[0].Groups[1].Value
    }
    return $report[0].Groups[2].Value
}

function Write-XgcLaunchers([string]$Dir, [string]$Trust, [string]$Publisher) {
    # 固定本次编译结果的摘要，窗口启动时不从项目或 DLL 重新推断信任。
    $proof = if ($Publisher) { ' --publisher ' + $Publisher + ' "%~dp0package.sig"' } else { '' }
    $launchers = @{
        'Open-Editor.cmd' = '"%~dp0xgc-editor.exe" "%~dp0projects\XGame"'
        'Play-XGame.cmd' = '"%~dp0xgc-player.exe" "%~dp0package"' + $proof
    }
    foreach ($name in $launchers.Keys) {
        $lines = @('@echo off', 'setlocal DisableDelayedExpansion',
            ($launchers[$name] + ' --trust-native-plugin ' + $Trust), 'exit /b %ERRORLEVEL%')
        [IO.File]::WriteAllLines((Join-Path $Dir $name), [string[]]$lines, [Text.Encoding]::ASCII)
    }
    $help = @(
        'XGame Core / XGame'
        ''
        '从空目录制作第一关'
        '双击 xgc-editor.exe，点左上角「工程」，拖入工具包外的空文件夹。'
        '选「收集关」并创建。拖动星星的红、绿轴改变路线，按 Ctrl+S 保存。'
        '点 Play，用 WASD 移动，点亮三颗星。停止后点「导出游戏」，把整个游戏目录交给玩家。'
        ''
        '打开随附的 XGame 示例'
        '仅在信任这份构建及其原生插件时使用以下启动器。'
        'Open-Editor.cmd  打开可编辑的示例项目 projects\XGame。'
        'Play-XGame.cmd   启动已打包的游戏 package，编辑工程后需重新打包才能生效。'
        '启动器只授权随构建提供的行为 DLL 与插件描述，文件改变时请重新构建。'
        '将本目录完整复制到新位置即可搬迁。'
        '命令行体检：xgc.exe check projects\XGame'
        ('导出独立游戏：xgc.exe export-game projects\XGame ..\Games\XGame-Windows --trust-native-plugin ' + $Trust)
        ('MCP 标准输入输出：xgc.exe mcp --project projects\XGame --trust-native-plugin ' + $Trust)
    )
    if ($Publisher) { $help += "包签名使用发布者公钥 $Publisher，请通过独立渠道核对。" }
    else { $help += '本次未签发发布者签名。' }
    # 工具和独立游戏均内嵌同一份字体，发布回执覆盖此说明文件。
    $help += ''
    $help += [IO.File]::ReadAllText((Join-Path $PSScriptRoot '..\xgc\crates\xgc-render\fonts\OFL.txt'))
    [IO.File]::WriteAllLines((Join-Path $Dir 'README.txt'), [string[]]$help, [Text.UTF8Encoding]::new($true))
}

function New-XgcRelease([string]$Dist, [string]$Bin, [string]$Project, [string]$Metadata, [string]$Key) {
    Assert-XgcPath $Dist
    $lock = [IO.File]::Open((Join-Path $Dist '.xgc-release.lock'), 'OpenOrCreate', 'ReadWrite', 'None')
    try {
        Restore-XgcRelease $Dist
        $id = [guid]::NewGuid().ToString('N')
        $stage = Join-Path $Dist ".stage-$id"
        [void](New-Item -Path $stage -ItemType Directory -ErrorAction Stop)
        foreach ($name in $script:XgcPrograms) {
            $src = Join-Path $Bin $name
            $dest = Join-Path $stage $name
            Assert-XgcPath $src
            [IO.File]::Copy($src, $dest)
            if ((Get-XgcHash $src) -cne (Get-XgcHash $dest)) { throw "复制期间程序改变：$name" }
        }
        $cli = Join-Path $stage 'xgc.exe'
        $game = Join-Path $stage 'projects\XGame'
        $package = Join-Path $stage 'package'
        $trust = Initialize-XgcProject $Project $game (Join-Path $Bin 'xgc_behaviors_demo.dll') $Metadata
        $null = Invoke-Xgc $cli @('check', $game)
        $null = Invoke-Xgc $cli @('pack', $game, $package)
        $publisher = ''
        if ($Key) {
            $signed = Invoke-Xgc $cli @('sign-package', $package, $Key, (Join-Path $stage 'package.sig'))
            if ($signed -cnotmatch '(?m)^publisher=([0-9a-f]{64})\r?$') { throw '未取得发布者公钥。' }
            $publisher = $Matches[1]
        }
        $hash = Test-XgcReplay $stage $trust $publisher
        Write-XgcLaunchers $stage $trust $publisher
        Write-XgcReceipt $stage $id $trust $publisher $hash
        Publish-XgcRelease $Dist $stage $Bin
        # 工具和玩家成品各自轮换。玩家目录不含开发工具、工程或分离签名。
        $live = Join-Path $Dist 'XGC'
        $delivery = Join-Path $Dist 'Games\XGame-Windows'
        $export = @('export-game', (Join-Path $live 'projects\XGame'), $delivery, '--trust-native-plugin', $trust)
        if ($Key) { $export += @('--publisher-key', $Key) }
        $null = Invoke-Xgc (Join-Path $live 'xgc.exe') $export
        Write-Host "玩家版已就绪。$delivery\XGame.exe 和 XGame.xgpak"
        Write-Host "发布完成。$Dist\XGC\Open-Editor.cmd 及 Play-XGame.cmd 已就绪。"
    } finally { $lock.Dispose() }
}
