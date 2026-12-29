# Windows PowerShell 5.1 即可运行。只读核验，不启动待验程序，不读写用户档案。
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string] $Archive,
    [Parameter(Mandatory)][ValidatePattern('^[0-9a-fA-F]{64}$')][string] $Sha256,
    [Parameter(Mandatory)][string] $Install
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.IO.Compression

function Assert-OrdinaryItem([IO.FileSystemInfo] $Item) {
    if ($Item.Attributes -band [IO.FileAttributes]::ReparsePoint) {
        throw "拒绝检查链接或重解析点 $($Item.Name)"
    }
}

function Get-StreamDigest([IO.Stream] $Content) {
    $sha = [Security.Cryptography.SHA256]::Create()
    try {
        return [BitConverter]::ToString($sha.ComputeHash($Content)).Replace('-', '')
    } finally {
        $sha.Dispose()
    }
}

$zipFile = Get-Item -LiteralPath $Archive -Force
$root = Get-Item -LiteralPath $Install -Force
if ($zipFile -isnot [IO.FileInfo] -or $root -isnot [IO.DirectoryInfo]) {
    throw 'Archive 应为压缩文件，Install 应为解压后的玩家目录。'
}
Assert-OrdinaryItem $zipFile
Assert-OrdinaryItem $root

# 摘要由交付者独立提供。整包核对和解读目录共用只读句柄。
$stream = $zipFile.OpenRead()
try {
    if ((Get-StreamDigest $stream) -ne $Sha256) {
        throw 'ZIP SHA-256 不符，请核对来源和版本。'
    }
    $stream.Position = 0
    $zip = [IO.Compression.ZipArchive]::new($stream, [IO.Compression.ZipArchiveMode]::Read)
    try {
        $prefix = 'Dawnline-Windows/'
        $entries = [Collections.Generic.Dictionary[string,object]]::new([StringComparer]::Ordinal)
        foreach ($entry in $zip.Entries) {
            if (!$entry.FullName.StartsWith($prefix, [StringComparison]::Ordinal) -or !$entry.Name) {
                throw "压缩包布局不符 $($entry.FullName)"
            }
            $entries.Add($entry.FullName.Substring($prefix.Length), $entry)
        }
        foreach ($required in 'Dawnline.exe', 'game.json', 'LICENSES.txt', 'package/cook.json') {
            if (!$entries.ContainsKey($required)) { throw "压缩包缺失 $required" }
        }

        # 从安装目录枚举实际项。压缩包中的名称仅用作查表键，不拼到本机路径上。
        $todo = [Collections.Generic.Stack[IO.DirectoryInfo]]::new()
        $todo.Push($root)
        $base = $root.FullName.TrimEnd('\').Length + 1
        while ($todo.Count) {
            foreach ($item in $todo.Pop().GetFileSystemInfos()) {
                Assert-OrdinaryItem $item
                $name = $item.FullName.Substring($base).Replace('\', '/')
                if ($item -is [IO.DirectoryInfo]) {
                    $todo.Push($item)
                    continue
                }
                if (!$entries.ContainsKey($name)) { throw "安装目录多出 $name" }
                $entry = $entries[$name]
                if ($item.Length -ne $entry.Length) { throw "长度不同 $name" }
                $content = $entry.Open()
                try {
                    $expected = Get-StreamDigest $content
                } finally {
                    $content.Dispose()
                }
                $installed = $item.OpenRead()
                try {
                    if ((Get-StreamDigest $installed) -ne $expected) { throw "内容不同 $name" }
                } finally {
                    $installed.Dispose()
                }
                [void] $entries.Remove($name)
            }
        }
        if ($entries.Count) { throw "安装目录缺失 $($entries.Keys -join ', ')" }
        Write-Output "Dawnline OK  files=$($zip.Entries.Count)  SHA-256=$Sha256"
    } finally {
        $zip.Dispose()
    }
} finally {
    $stream.Dispose()
}
