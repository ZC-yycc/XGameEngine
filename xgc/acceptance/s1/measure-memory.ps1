#requires -Version 7.0
# 单独起进程按 PID 观测 WDDM，不把轮询开销混进 CPU / GPU 计时收据。
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Executable,
    [ValidateSet(50000, 200000)][int]$Instances = 200000
)
$ErrorActionPreference = 'Stop'
$category = [Diagnostics.PerformanceCounterCategory]::new('GPU Process Memory')
if (-not $category.ReadCategory().Contains('Dedicated Usage')) {
    throw '本机未提供 WDDM 进程专用内存计数器'
}
$start = [Diagnostics.ProcessStartInfo]::new(
    (Resolve-Path -LiteralPath $Executable).Path,
    'static_city --exact --ignored --nocapture --test-threads=1'
)
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
$start.Environment['XGC_S1_INSTANCES'] = "$Instances"
$start.Environment['XGC_S1_WARMUP'] = '100'
$start.Environment['XGC_S1_SAMPLES'] = '20'
$start.Environment['XGC_S1_GPU_TIMESTAMPS'] = '1'
[void]$start.Environment.Remove('XGC_S1_RGBA8_OUT')

$changes = [Collections.Generic.List[object]]::new()
$polls = 0
$active = 0
$peak = 0L
$previous = -1L
$maxGap = 0
$clock = [Diagnostics.Stopwatch]::StartNew()
$process = [Diagnostics.Process]::Start($start)
try {
    $stdout = $process.StandardOutput.ReadToEndAsync()
    $stderr = $process.StandardError.ReadToEndAsync()
    $prefix = "pid_$($process.Id)_luid_"
    $last = 0
    do {
        $readings = $category.ReadCategory()
        $now = $clock.ElapsedMilliseconds
        $maxGap = [Math]::Max([long]$maxGap, ($now - $last))
        $last = $now
        $polls++
        # 同一时刻按适配器求和，不能把各适配器不同时间的峰值相加。
        $bytes = 0L
        foreach ($counter in $readings['Dedicated Usage'].Values) {
            if ($counter.InstanceName.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) {
                $bytes += $counter.RawValue
            }
        }
        if ($bytes -gt 0) { $active++ }
        if ($bytes -gt $peak) { $peak = $bytes }
        if ($bytes -ne $previous) {
            $changes.Add([ordered]@{elapsed_ms = $now; dedicated_bytes = $bytes})
            $previous = $bytes
        }
    } until ($process.WaitForExit(10))
    $output = $stdout.GetAwaiter().GetResult()
    $errors = $stderr.GetAwaiter().GetResult()
    if ($process.ExitCode -ne 0) { throw "$output $errors" }
    if ($output -notmatch '(?m)^S1_RESULT (.+)$') { throw '未得到静态城实测结果' }
    $result = $Matches[1] | ConvertFrom-Json
    if ($result.workload.instances -ne $Instances -or $result.gpu.passes_per_frame -ne 7 -or
        $result.draw_calls.directional_shadow -ne 4 -or $result.draw_calls.main_geometry -ne 1) {
        throw '静态城场景或绘制通道与验收口径不一致'
    }
    if ($active -lt 10) { throw '缺少有效的进程专用内存采样' }
    [ordered]@{
        counter = 'GPU Process Memory\Dedicated Usage'
        pid = $process.Id
        instances = $Instances
        adapter = $result.adapter
        evidence = $result.evidence
        warmup = $result.warmup
        samples = $result.samples
        polls = $polls
        nonzero_polls = $active
        max_poll_gap_ms = $maxGap
        duration_ms = $clock.ElapsedMilliseconds
        peak_sampled_bytes = $peak
        budget_bytes = 3000000000L
        changes = $changes
    } | ConvertTo-Json -Depth 6
    if ($peak -gt 3000000000L) { throw 'S1 进程专用内存采样峰值超过 3 GB' }
} finally {
    $process.Dispose()
}
