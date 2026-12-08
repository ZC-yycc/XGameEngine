# Keep this file ASCII for Windows PowerShell 5.1.
[CmdletBinding()]
param(
    [Parameter(Mandatory)] [string]$Dll,
    [Parameter(Mandatory)] [string]$OutDir
)

$ErrorActionPreference = 'Stop'
$dllSource = (Resolve-Path -LiteralPath $Dll).Path
$metadataSource = Join-Path $PSScriptRoot 'plugin.json'
$out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutDir)
if (Test-Path -LiteralPath $out) { throw "Output already exists: $out" }

function Hash-File([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

$declaration = [ordered]@{
    metadata = 'Plugins/behaviors.json'
    library = 'Plugins/behaviors.dll'
    metadata_sha256 = Hash-File $metadataSource
    library_sha256 = Hash-File $dllSource
}
$components = [object[]](ConvertFrom-Json -InputObject (Get-Content -Raw -LiteralPath (Join-Path $PSScriptRoot 'migration-components.json')))
[void][IO.Directory]::CreateDirectory((Join-Path $out 'Plugins'))
$dllCopy = Join-Path $out $declaration.library
$metadataCopy = Join-Path $out $declaration.metadata
[IO.File]::Copy($dllSource, $dllCopy)
[IO.File]::Copy($metadataSource, $metadataCopy)
if ((Hash-File $dllCopy) -cne $declaration.library_sha256 -or (Hash-File $metadataCopy) -cne $declaration.metadata_sha256) {
    throw 'A source file changed during copying. Prepare a fresh directory.'
}
$map = [ordered]@{ format_version = 1; native_plugins = @($declaration); components = $components }
$mapPath = Join-Path $out 'plugin-map.json'
[IO.File]::WriteAllText($mapPath, ($map | ConvertTo-Json -Depth 10), [Text.UTF8Encoding]::new($false))
$mapPath
