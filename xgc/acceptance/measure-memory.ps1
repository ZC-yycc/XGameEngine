#requires -Version 7.0
# 单独起进程按 PID 观测 WDDM，不把轮询开销混进 CPU / GPU 计时收据。
[CmdletBinding(DefaultParameterSetName = 'City')]
param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(ParameterSetName = 'City')][ValidateSet(50000, 200000)][int]$Instances = 200000,
    [Parameter(Mandatory, ParameterSetName = 'Crowd')][switch]$Crowd,
    [Parameter(Mandatory, ParameterSetName = 'Stream')][switch]$Streaming,
    [Parameter(Mandatory, ParameterSetName = 'Editor')][switch]$Editor,
    [Parameter(Mandatory, ParameterSetName = 'System')]
    [ValidateSet('physics_yard_gpu', 'script_city_gpu')][string]$SystemTest
)
$ErrorActionPreference = 'Stop'
$category = [Diagnostics.PerformanceCounterCategory]::new('GPU Process Memory')
if (-not $category.ReadCategory().Contains('Dedicated Usage')) {
    throw '本机未提供 WDDM 进程专用内存计数器'
}
$test = if ($Editor) {
    'app::editor_city_tests::editor_city_50k'
} elseif ($Streaming) {
    'streaming'
} elseif ($Crowd) {
    'crowd_500x200'
} elseif ($SystemTest) {
    $SystemTest.ToLowerInvariant()
} else {
    'static_city'
}
$start = [Diagnostics.ProcessStartInfo]::new(
    (Resolve-Path -LiteralPath $Executable).Path,
    "$test --exact --ignored --nocapture --test-threads=1"
)
$start.UseShellExecute = $false
$start.CreateNoWindow = $true
$start.RedirectStandardOutput = $true
$start.RedirectStandardError = $true
if ($Editor) {
    $start.Environment['XGC_S6_GPU_TIMESTAMPS'] = '1'
} elseif ($Streaming) {
    # 由采集器核对输入指纹。拒绝用默认小样本或离屏进程替代实窗。
    if ($env:XGC_S5_PROFILE -ne '2gib' -or $env:XGC_S5_WINDOW -ne '1' -or
        $env:XGC_S5_GPU_TIMESTAMPS -ne '1' -or $env:XGC_S5_SESSION -cnotmatch '^session-memory-[a-f0-9]{32}-[1-5]$') {
        throw '请通过 S5 内存采集器启动实窗观测'
    }
    $mask = [Diagnostics.Process]::GetCurrentProcess().ProcessorAffinity.ToInt64()
} elseif ($Crowd) {
    $start.Environment['XGC_S3_GPU_TIMESTAMPS'] = '1'
} elseif (-not $SystemTest) {
    $start.Environment['XGC_S1_INSTANCES'] = "$Instances"
    $start.Environment['XGC_S1_WARMUP'] = '100'
    $start.Environment['XGC_S1_SAMPLES'] = '20'
    $start.Environment['XGC_S1_GPU_TIMESTAMPS'] = '1'
    [void]$start.Environment.Remove('XGC_S1_RGBA8_OUT')
}

$recordTimes = $Streaming -or $PSCmdlet.ParameterSetName -eq 'City'
if ($recordTimes) { $ticks = [Collections.Generic.List[long]]::new() }
$changes = [Collections.Generic.List[object]]::new()
$polls = 0
$active = 0
$peak = 0L
$workingSet = 0L
$previous = -1L
$maxGap = 0
$clock = [Diagnostics.Stopwatch]::StartNew()
$process = [Diagnostics.Process]::Start($start)
try {
    if ($Streaming -and $process.ProcessorAffinity.ToInt64() -ne $mask) {
        throw '子进程没有继承采集器的处理器掩码'
    }
    $stdout = $process.StandardOutput.ReadToEndAsync()
    $stderr = $process.StandardError.ReadToEndAsync()
    $prefix = "pid_$($process.Id)_luid_"
    $last = 0
    do {
        if ($PSCmdlet.ParameterSetName -ne 'City') {
            # 基准内的工作集读数在画面对照前，外层继续观测到进程结束。
            $process.Refresh()
            try {
                $workingSet = [Math]::Max($workingSet, $process.PeakWorkingSet64)
            } catch {
                if (-not $process.HasExited) { throw }
            }
        }
        $readings = $category.ReadCategory()
        $now = $clock.ElapsedMilliseconds
        $maxGap = [Math]::Max([long]$maxGap, ($now - $last))
        $last = $now
        $polls++
        if ($recordTimes) { $ticks.Add($now) }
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
    if ($Streaming -and $process.ExitCode -ne 0) {
        # PowerShell 的异常格式化会折行并添加前缀。Python 按 Rust 原始行首识别失败分区。
        [Console]::Error.WriteLine($output)
        [Console]::Error.WriteLine($errors)
        exit $process.ExitCode
    }
    if ($process.ExitCode -ne 0) { throw "$output $errors" }
    if ($output -notmatch 'test result: ok\. 1 passed; 0 failed; 0 ignored;') {
        throw "未实际执行预期的单项基准 $test"
    }
    if ($PSCmdlet.ParameterSetName -ne 'City') {
        if ($Editor) {
            if ($output -notmatch "s6 fixture=project-$($process.Id)-\d+ entities=50000 parents=49949 mesh_entities=2000 " -or
                $output -notmatch 's6 viewport_gpu_timestamp=measured capture_off_on_rgba_equal_bytes=1440000 ' -or
                $output -notmatch 's6 after_viewport process_working_set_bytes=\d+ process_lifetime_peak_working_set_bytes=([1-9]\d*) ') {
                throw '编辑器工作量、视口计时或工作集异常'
            }
            $budget = 1000000000L
        } elseif ($Streaming) {
            if ($output -notmatch "S5 run_dir=.*\\2gib-$($process.Id)-\d+" -or
                $output -notmatch 'S5 profile=2gib steps=3600 simulated_seconds=60\.000 zones=128 ' -or
                $output -notmatch 'S5 gpu_pass_sum samples=3600 ' -or
                $output -notmatch 'S5 first_use_zones=128 visible_zone_colors=128 final_frame=3599 .*peak_process_ram_bytes=Some\(([1-9][0-9]*)\)') {
                throw '流式基准的进程、窗口、帧数或工作集异常'
            }
            $budget = 2000000000L
        } elseif ($Crowd) {
            if ($output -notmatch 'S3 characters=500 joints_per_character=200 animation_instances=2000 .*resolution=1920x1080 msaa=1 ' -or
                $output -notmatch 'S3 verified characters=500 sampled_joints_per_frame=100000 animation_instances=2000 main_skin_draws=500 logical_passes=2 ' -or
                $output -notmatch 'initial_state_hash=237957b9916bf134 warm_state_hash=c48bae55116bf134 steady_end_state_hash=4e517021916bf134\b' -or
                $output -notmatch 'S3 gpu_timestamp_period_ns=\S+ passes_per_frame=3\b' -or
                $output -notmatch 'S3 gpu_pass_sum samples=120 ' -or
                $output -notmatch 'S3 warm_rgba8_hash=[0-9a-f]{16}\b' -or
                $output -notmatch 'peak_process_working_set_bytes=Some\(([1-9][0-9]*)\)') {
                throw '人群场景、哈希、工作集或绘制通道与验收口径不一致'
            }
            $budget = 2000000000L
        } else {
            if ($test -eq 'physics_yard_gpu') {
                $workload = 'GPU Yard instances=25000 draw_calls=1 warmup=18 samples=24 '
                $result = 'S2 verified dynamic=5000 static=20000 .*hash=d7fe20bac91574d5\b'
            } else {
                $workload = 'GPU City instances=10000 draw_calls=1 warmup=32 samples=240 '
                $result = 'S4 verified scripts=10000 hash=ddb35c3a8cba6fe5\b'
            }
            if ($output -notmatch ($workload + 'size=1920x1080 msaa=1 ') -or
                $output -notmatch $result -or $output -notmatch 'GPU pass_sum p50_ms=' -or
                $output -notmatch 'GPU peak_working_set_bytes=Some\(([1-9][0-9]*)\)') {
                throw "$test 规模、渲染通道、世界哈希或工作集异常"
            }
            $budget = 1000000000L
        }
        $workingSet = [Math]::Max($workingSet, [long]$Matches[1])
        $evidence = [ordered]@{
            peak_working_set_bytes = $workingSet
            benchmark_log = $output -split "\r?\n"
        }
    } else {
        if ($output -notmatch '(?m)^S1_RESULT (.+)$') { throw '未得到静态城实测结果' }
        $result = $Matches[1] | ConvertFrom-Json
        if ($output -notmatch "S1_FIXTURE assets-$($process.Id)-\d+" -or
            $result.workload.instances -ne $Instances -or $result.gpu.passes_per_frame -ne 7 -or
            $result.draw_calls.directional_shadow -ne 4 -or $result.draw_calls.main_geometry -ne 1) {
            throw '静态城场景或绘制通道与验收口径不一致'
        }
        $budget = 3000000000L
        $evidence = [ordered]@{
            # 保留逐帧样本及实际进程身份，让离线复核能排除错档和漏绘。
            benchmark_log = $output -split "\r?\n"
        }
    }
    if ($active -lt 10) { throw '缺少有效的进程专用内存采样' }
    $receipt = [ordered]@{
        counter = 'GPU Process Memory\Dedicated Usage'
        pid = $process.Id
        polls = $polls
        nonzero_polls = $active
        max_poll_gap_ms = $maxGap
        duration_ms = $clock.ElapsedMilliseconds
        peak_sampled_bytes = $peak
        budget_bytes = $budget
        changes = $changes
    }
    if ($recordTimes) { $receipt.poll_ms = $ticks }
    if ($Streaming) { $receipt.affinity = $mask }
    ($receipt + $evidence) | ConvertTo-Json -Depth 6
    # S1 只约束显存。S2 至 S6 只有总预算，保守地把两个峰值相加。
    if ($peak + $workingSet -gt $budget) { throw "$test 超过内存预算 $budget B" }
} finally {
    $process.Dispose()
}
