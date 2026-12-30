#Requires -Version 5.1
# 一键构建与编辑准备都只从 XGC 工作区和受信插件源码生成产物。
[CmdletBinding(DefaultParameterSetName='Release')]
param(
    [switch]$Offline,
    [Parameter(ParameterSetName='Prepare')][switch]$PrepareProject,
    [Parameter(ParameterSetName='Release')][string]$PublisherKey
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
. (Join-Path $PSScriptRoot 'release.ps1')

function Find-XgcCargo {
    $found = Get-Command cargo.exe -CommandType Application -ErrorAction SilentlyContinue
    if ($found) { return $found.Source }
    # 从资源管理器双击时 PATH 可能尚未继承 rustup 的设置。
    $fallback = Join-Path $env:USERPROFILE '.cargo\bin\cargo.exe'
    if (Test-Path -LiteralPath $fallback -PathType Leaf) { return $fallback }
    throw '未找到 cargo.exe，请先安装 Rust MSVC 工具链。'
}

function Enable-XgcMsvc {
    # 只在桌面库缺失且调用者未指定库路径时采用同工具集的 onecore。
    if ($env:LIB) { return $false }
    $programs = [Environment]::GetFolderPath('ProgramFilesX86')
    $vswhere = Join-Path $programs 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (!(Test-Path -LiteralPath $vswhere)) { return $false }
    $vs = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
    if (!$vs) { return $false }
    $vc = Get-ChildItem -LiteralPath (Join-Path $vs 'VC\Tools\MSVC') -Directory -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending | Select-Object -First 1
    if (!$vc -or (Test-Path -LiteralPath "$vc\lib\x64\msvcrt.lib") -or
        !(Test-Path -LiteralPath "$vc\lib\onecore\x64\msvcrt.lib")) { return $false }
    $kit = Join-Path $programs 'Windows Kits\10'
    $sdk = Get-ChildItem -LiteralPath (Join-Path $kit 'Lib') -Directory -ErrorAction SilentlyContinue |
        Sort-Object Name -Descending | Select-Object -First 1
    if (!$sdk) { return $false }
    $inc = Join-Path $kit ('Include\' + $sdk.Name)
    $libs = @("$vc\lib\onecore\x64", "$sdk\ucrt\x64", "$sdk\um\x64")
    $headers = @("$vc\include", "$inc\ucrt", "$inc\um", "$inc\shared")
    foreach ($path in ($libs + $headers)) {
        if (!(Test-Path -LiteralPath $path -PathType Container)) { return $false }
    }
    $env:LIB = $libs -join ';'
    $env:INCLUDE = $headers -join ';'
    return $true
}

# 签发私钥只传给签发命令，既不写进构建日志，也不放进发布目录。
if ($PublisherKey) {
    $PublisherKey = (Resolve-Path -LiteralPath $PublisherKey).Path
    if ($PublisherKey.StartsWith($root + '\', [StringComparison]::OrdinalIgnoreCase) -or
        !(Test-Path -LiteralPath $PublisherKey -PathType Leaf)) {
        throw '请指定仓库外保存的发布者私钥。'
    }
    Assert-XgcPath $PublisherKey
}
$cargo = Find-XgcCargo
$engine = Join-Path $root 'xgc'
$plugin = Join-Path $engine 'examples\behaviors-plugin'
$target = Join-Path $engine 'target'
$bin = Join-Path $target 'release'
$project = Join-Path $root 'projects\XGame'
$metadata = Join-Path $plugin 'plugin.json'
$dist = Join-Path $root 'dist'
$logging = !$PublisherKey
if ($logging) { Start-Transcript -LiteralPath (Join-Path $root 'build-release.log') -Force | Out-Null }
Push-Location $engine
try {
    if (Enable-XgcMsvc) { Write-Warning '桌面库缺失，显式使用 MSVC onecore 和 Windows SDK。' }
    $build = @{ Cargo = $cargo; Target = $target; Offline = $Offline }
    if (!$PrepareProject) {
        [void][IO.Directory]::CreateDirectory($dist)
        Assert-XgcPath $dist
        # 单独解析播放器依赖，避免 Cargo 将编辑器的窗口特性合并进正式模板。
        Build-XgcTargets @build -Manifest (Join-Path $engine 'Cargo.toml') -Packages @('xgc-cli', 'xgc-editor')
        Build-XgcTargets @build -Manifest (Join-Path $engine 'Cargo.toml') -Packages @('xgc-player')
    }
    Build-XgcTargets @build -Manifest (Join-Path $plugin 'Cargo.toml') -Packages @('xgc-behaviors-demo')
    if ($PrepareProject) {
        $trust = Initialize-XgcProject $project $project (Join-Path $bin 'xgc_behaviors_demo.dll') $metadata
        [IO.File]::WriteAllText((Join-Path $bin 'xgame-plugin-trust.txt'), $trust, [Text.Encoding]::ASCII)
        Write-Host "项目已就绪：$project"
        Write-Host "--trust-native-plugin $trust"
    } else {
        New-XgcRelease $dist $bin $project $metadata $PublisherKey
    }
} finally {
    Pop-Location
    if ($logging) { Stop-Transcript | Out-Null }
}
