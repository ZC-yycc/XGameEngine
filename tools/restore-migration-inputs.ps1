# Offline regression data only. Never extract the old Cargo project, DLLs or editor.
# Keep ASCII for the in-box Windows PowerShell used by Cargo tests.
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$tag = 'xgame-freeze-2026-12-28'
$commit = '1734c51274954fe6c8e78453755a16d57de23fb8'
$tree = 'fa30c6dbec918d71983bee6804dd07b8af0c0250'
$parent = Join-Path $root 'tmp/xgc-migration-inputs'
$target = Join-Path $parent 'XGame'
$paths = @('Prefabs', 'Resources', 'Scenes', 'Scripts', 'input.ron', 'project.ron')
$actual = git -C $root rev-parse --verify --quiet ("{0}:projects/XGame" -f $commit)
if ($LASTEXITCODE -ne 0 -or $actual -ne $tree) {
    throw "Missing frozen input. Run git fetch origin tag $tag and retry."
}

# Verify existing files, including those published by another test process.
function Test-MigrationInputs([string]$Directory) {
    $rows = @(git -C $root ls-tree -r $tree -- $paths)
    if ($LASTEXITCODE -ne 0 -or $rows.Count -ne 43) { throw 'Unexpected migration input tree' }
    $entries = @(Get-ChildItem -LiteralPath $Directory -File -Force -Recurse)
    if ($entries.Count -ne $rows.Count) { throw "Incomplete migration inputs: $Directory" }
    foreach ($row in $rows) {
        if ($row -notmatch '^100644 blob ([a-f0-9]{40})\t(.+)$') { throw 'Invalid Git entry' }
        $path = Join-Path $Directory $Matches[2]
        $expected = $Matches[1]
        $digest = git -C $root hash-object --no-filters -- $path
        if ($LASTEXITCODE -ne 0 -or $digest -ne $expected) { throw "Changed migration input: $path" }
    }
}

if (!(Test-Path -LiteralPath $target)) {
    [void][IO.Directory]::CreateDirectory($parent)
    $temp = Join-Path $parent ([Guid]::NewGuid().ToString('N'))
    $zip = $temp + '.zip'
    try {
        git -C $root -c core.autocrlf=false archive --format=zip "--output=$zip" $tree -- $paths
        if ($LASTEXITCODE -ne 0) { throw 'Could not export migration inputs' }
        Add-Type -AssemblyName System.IO.Compression.FileSystem
        [IO.Compression.ZipFile]::ExtractToDirectory($zip, $temp)
        Test-MigrationInputs $temp
        try {
            [IO.Directory]::Move($temp, $target)
        } catch [IO.IOException] {
            if (!(Test-Path -LiteralPath $target -PathType Container)) { throw }
            Test-MigrationInputs $target
        }
    } finally {
        if (Test-Path -LiteralPath $zip) { Remove-Item -LiteralPath $zip }
        if ((Test-Path -LiteralPath $temp) -and
            (Split-Path -Parent (Resolve-Path -LiteralPath $temp).Path) -eq (Resolve-Path -LiteralPath $parent).Path) {
            Remove-Item -LiteralPath $temp -Recurse -Force
        }
    }
} else {
    Test-MigrationInputs $target
}
Write-Output $target
