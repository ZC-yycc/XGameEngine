#Requires -Version 7.0
# 在 Window 锁内调用。只向本次新建的输出目录写入，每档独立准备当前工程和插件。
param([Parameter(Mandatory)][string]$Output,[Parameter(Mandatory)][string]$Target)
$ErrorActionPreference='Stop'
$root=(Resolve-Path (Join-Path $PSScriptRoot '../../../..')).Path
. (Join-Path $root 'tools/release.ps1')
$exe=Join-Path $Target 'debug/examples/ui_edit.exe'
$dll=Join-Path $Target 'debug/xgc_behaviors_demo.dll'
$metadata=Join-Path $root 'xgc/examples/behaviors-plugin/plugin.json'
$sample=Join-Path $root 'projects/XGame'
function Get-XgcEditInputs([string]$Path) {
    Get-ChildItem -LiteralPath $Path -File -Recurse -Force | Sort-Object FullName | ForEach-Object {
        $rel=[IO.Path]::GetRelativePath($Path,$_.FullName).Replace('\','/')
        "$rel $($_.Length) $($_.LastWriteTimeUtc.Ticks) $(Get-XgcHash $_.FullName)"
    }
}
$before=@(Get-XgcEditInputs $sample)
if (!$before.Count) { throw 'Missing XGame inputs' }
$dir=(New-Item -ItemType Directory -Path $Output).FullName
$before|Set-Content -LiteralPath (Join-Path $dir 'before.txt') -Encoding utf8
try{
    foreach($width in 1280,1440,1920){
        $case=(New-Item -ItemType Directory -Path (Join-Path $dir $width)).FullName
        $project=Join-Path $case 'XGame'
        # 准备入口会取得项目写锁，所以先复制，不能直接传仓库源目录。
        Copy-Item -LiteralPath $sample -Destination $project -Recurse
        $null=Initialize-XgcProject $project $project $dll $metadata
        $inputs=@(Get-XgcEditInputs $project)
        $inputs|Set-Content -LiteralPath (Join-Path $case 'inputs.txt') -Encoding utf8
        $scene=Join-Path $project 'scenes/showcase.json'
        $digest=Get-XgcHash $scene
        if ($digest -ne (Get-XgcHash (Join-Path $sample 'scenes/showcase.json'))){ throw 'Scene copy mismatch' }
        & $exe $case $width 2>&1 | Tee-Object -FilePath (Join-Path $case 'window.log')
        if ($LASTEXITCODE) {throw "Window failed at $width"}
        $after=@(Get-XgcEditInputs $project)
        $after|Set-Content -LiteralPath (Join-Path $case 'outputs.txt') -Encoding utf8
        $changes=@(Compare-Object $inputs $after | ForEach-Object { $_.InputObject } )
        if ($changes.Count -ne 2 -or ($changes -notmatch '^scenes/showcase\.json ') -or (Get-XgcHash $scene) -eq $digest){
            $changes
            throw "Unexpected writes at $width"
        }
        "$width before=$digest after=$(Get-XgcHash $scene)"
    }
}finally{
    $original=@(Get-XgcEditInputs $sample)
    $original|Set-Content -LiteralPath (Join-Path $dir 'after.txt') -Encoding utf8
    if(Compare-Object $before $original){throw 'Source project changed'}
    "XGame unchanged $($original.Count) files"
}
