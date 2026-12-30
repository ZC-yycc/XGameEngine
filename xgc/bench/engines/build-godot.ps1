param([Parameter(Mandatory)][string]$Editor)
$ErrorActionPreference = 'Stop'
$project = [IO.Path]::GetFullPath("$PSScriptRoot/results/godot")
New-Item -ItemType Directory -Force -Path $project | Out-Null
Copy-Item "$PSScriptRoot/godot/*" $project
& $Editor --headless --path $project --check-only --script grid.gd
if ($LASTEXITCODE) { exit $LASTEXITCODE }
& $Editor --headless --path $project --export-release "Windows Desktop" "$project/../Grid.exe"
exit $LASTEXITCODE
