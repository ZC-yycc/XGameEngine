param([Parameter(Mandatory)][string]$Editor)
$ErrorActionPreference = 'Stop'
$project = [IO.Path]::GetFullPath("$PSScriptRoot/results/unity")
New-Item -ItemType Directory -Force -Path "$project/Assets/Editor","$project/Packages","$project/ProjectSettings" | Out-Null
Copy-Item "$PSScriptRoot/GridBench.cs" "$project/Assets/"
Copy-Item "$PSScriptRoot/BuildGrid.cs" "$project/Assets/Editor/"
Set-Content -Encoding ascii "$project/Packages/manifest.json" '{"dependencies":{"com.unity.modules.physics":"1.0.0","com.unity.modules.imageconversion":"1.0.0"}}'
Set-Content -Encoding ascii "$project/ProjectSettings/ProjectVersion.txt" 'm_EditorVersion: 6000.5.9f1'
$process = Start-Process -FilePath $Editor -ArgumentList @(
    '-batchmode','-quit','-nographics','-buildTarget','win64','-projectPath',"`"$project`"",
    '-executeMethod','BuildGrid.Build','-logFile',"`"$project/build.log`""
) -WindowStyle Hidden -Wait -PassThru
Get-Content "$project/build.log" -Tail 20
exit $process.ExitCode
