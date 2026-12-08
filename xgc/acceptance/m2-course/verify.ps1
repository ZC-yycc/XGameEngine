# Keep this file ASCII for Windows PowerShell 5.1.
[CmdletBinding()]
param(
    [Parameter(Mandatory)]
    [string]$OutDir,
    [string]$BinDir = 'xgc/target/debug',
    [string]$PluginMap,
    [switch]$CompareOnly
)

$ErrorActionPreference = 'Stop'
$frames = 37255
$captures = '1222,11795,12308,22595,23808,37255'
$reference = Join-Path $PSScriptRoot 'golden'
$recording = Join-Path $PSScriptRoot 'input.txt'
$out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($OutDir)
$env:RUST_TEST_THREADS = '1'

function Invoke-Logged([string]$Program, [string]$Run, [string[]]$Arguments) {
    $stdout = Join-Path $out "$Run.stdout.txt"
    $stderr = Join-Path $out "$Run.stderr.txt"
    $quoted = $Arguments | ForEach-Object { '"' + $_ + '"' }
    $start = [Diagnostics.ProcessStartInfo]::new($Program, ($quoted -join ' '))
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.StandardOutputEncoding = [Text.Encoding]::UTF8
    $start.StandardErrorEncoding = [Text.Encoding]::UTF8
    $process = [Diagnostics.Process]::Start($start)
    try {
        $output = $process.StandardOutput.ReadToEndAsync()
        $errors = $process.StandardError.ReadToEndAsync()
        $process.WaitForExit()
        [IO.File]::WriteAllText($stdout, $output.GetAwaiter().GetResult())
        [IO.File]::WriteAllText($stderr, $errors.GetAwaiter().GetResult())
        if ($process.ExitCode -ne 0) {
            throw "$Run failed (exit $($process.ExitCode)). See $stdout and $stderr."
        }
    } finally {
        $process.Dispose()
    }
}

function Read-Text([string]$Path) {
    [IO.File]::ReadAllText($Path).Replace("`r`n", "`n").TrimEnd("`n")
}

function Read-Hash([string]$Path) {
    (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash
}

if (!$CompareOnly) {
    if (!$PluginMap) { throw 'Provide -PluginMap from the BehaviorsDemo prepare-migration.ps1 script.' }
    $map = (Resolve-Path -LiteralPath $PluginMap).Path
    $bin = (Resolve-Path -LiteralPath $BinDir).Path
    $cli = Join-Path $bin 'xgc.exe'
    $player = Join-Path $bin 'xgc-player.exe'
    $author = Join-Path $bin 'examples/m2_course.exe'
    foreach ($program in @($cli, $player, $author)) {
        if (!(Test-Path -LiteralPath $program -PathType Leaf)) { throw "Missing executable: $program" }
    }
    if (Test-Path -LiteralPath $out) { throw "Output already exists: $out" }
    [void][IO.Directory]::CreateDirectory($out)
    $legacy = (Resolve-Path -LiteralPath (Join-Path $PSScriptRoot '../../../projects/XGame')).Path
    $migrated = Join-Path $out 'migrated'
    $project = Join-Path $out 'project'
    $package = Join-Path $out 'package'
    Invoke-Logged $cli 'migrate' @('migrate', $legacy, $migrated, '--plugin-map', $map)
    Invoke-Logged $cli 'check-migrated' @('check', $migrated)
    Invoke-Logged $author 'create-course' @($migrated, $project)
    Invoke-Logged $cli 'check-course' @('check', $project)
    Invoke-Logged $cli 'pack' @('pack', $project, $package)

    # GPU use is sequential. Neither project directory is at its former path in the cooked runs.
    Invoke-Logged $player 'native-headless' @($project, "$frames", '--replay', $recording, (Join-Path $out 'native-headless'), '--capture', $captures)
    Invoke-Logged $player 'native-window' @($project, '--replay', $recording, (Join-Path $out 'native-window'), '--capture', $captures)
    [IO.Directory]::Move($project, (Join-Path $out 'source-course'))
    [IO.Directory]::Move($migrated, (Join-Path $out 'source-migrated'))
    Invoke-Logged $player 'cooked-headless' @($package, "$frames", '--replay', $recording, (Join-Path $out 'cooked-headless'), '--capture', $captures)
    Invoke-Logged $player 'cooked-window' @($package, '--replay', $recording, (Join-Path $out 'cooked-window'), '--capture', $captures)
}

# The trace digest covers every fixed step, including the scene generation and mixed PCM.
$expectedTrace = Read-Text (Join-Path $reference 'trace.sha256')
$expectedMarkers = [IO.File]::ReadAllLines((Join-Path $reference 'milestones.txt')) -join "`n"
$expectedSummary = Read-Text (Join-Path $reference 'summary.txt')
$expectedGpu = Read-Text (Join-Path $reference 'gpu.txt')
foreach ($run in @('native-headless', 'native-window', 'cooked-headless', 'cooked-window')) {
    $dir = Join-Path $out $run
    if ((Read-Text (Join-Path $out "$run.stdout.txt")) -cne $expectedSummary) {
        throw "$run final state differs from the golden"
    }
    $trace = Join-Path $dir 'trace.txt'
    if ((Read-Hash $trace) -ne $expectedTrace) { throw "$run trace differs from the golden: $trace" }
    $log = [IO.File]::ReadAllLines((Join-Path $out "$run.stderr.txt"))
    $markers = ($log | Where-Object { $_.StartsWith('[lua] M2_COURSE_') }) -join "`n"
    if ($markers -cne $expectedMarkers) { throw "$run milestone sequence differs from the golden" }
    if ($run.EndsWith('-window')) {
        $timing = @($log | Where-Object { $_.StartsWith('replay window: ') })
        if ($timing.Count -ne 1 -or $timing[0] -notmatch '^replay window: elapsed_s=([0-9.]+) renders=([0-9]+) audio_active=true$') {
            throw "$run did not report an active audio device and window timing"
        }
        if ([double]::Parse($Matches[1], [Globalization.CultureInfo]::InvariantCulture) -lt ($frames / 60.0) -or [long]$Matches[2] -lt ($frames / 4)) {
            throw "$run did not play the full fixed-step duration with window rendering"
        }
        Write-Host "$run $($timing[0])"
    }
    if ((Read-Text (Join-Path $dir 'gpu.txt')) -cne $expectedGpu) {
        throw "$run GPU fingerprint differs from the golden"
    }
    foreach ($step in ($captures -split ',')) {
        $image = "frame-$step.png"
        $hud = "frame-$step.hud.txt"
        if ((Read-Hash (Join-Path $dir $image)) -ne (Read-Hash (Join-Path $reference $image))) {
            throw "$run $image differs from the golden"
        }
        if ((Read-Text (Join-Path $dir $hud)) -cne (Read-Text (Join-Path $reference $hud))) {
            throw "$run $hud differs from the golden"
        }
    }
}
Write-Host "All four M2 runs match the fixed-step, HUD and GPU goldens: $out"
