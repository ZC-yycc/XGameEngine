# 两套工作区都保留 Cargo 退出码。失败时在公开检查中列出测试名和错误位置。
cargo test --locked --color never @args 2>&1 | Tee-Object -Variable testLog
$code = $LASTEXITCODE
if ($code -ne 0) {
  $testLog | ForEach-Object { "$_" } |
    Where-Object { $_ -match '^test [\w:.-]+ \.\.\. FAILED$|^thread .+ panicked at |^error(\[E\d+\])?: |^\s+--> |fatal error LNK\d+' } |
    Select-Object -First 8 | ForEach-Object {
      $msg = $_.Substring(0, [Math]::Min($_.Length, 300))
      $msg = $msg.Replace('%', '%25').Replace([string][char]13, '%0D').Replace([string][char]10, '%0A')
      Write-Output "::error::$msg"
    }
}
exit $code
