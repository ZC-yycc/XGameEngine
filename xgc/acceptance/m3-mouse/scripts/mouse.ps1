param(
  [Parameter(Mandatory=$true)][string]$Exe,
  [Parameter(Mandatory=$true)][string]$Project,
  [Parameter(Mandatory=$true)][string]$OutDir,
  [double]$HandleX = -1,
  [double]$HandleY = -1,
  [double]$DragX = 80,
  [double]$DragY = 0,
  [switch]$Drag,
  [switch]$ProbeSave
)
$ErrorActionPreference = 'Stop'
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
if (-not ('XgcMouse' -as [type])) {
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class XgcMouse {
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int X, int Y);
  [DllImport("user32.dll")] public static extern void mouse_event(uint dwFlags, uint dx, uint dy, uint dwData, UIntPtr dwExtraInfo);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  public struct RECT { public int Left, Top, Right, Bottom; }
}
"@
}
[void][XgcMouse]::SetProcessDPIAware()
function Capture([string]$name) {
  $bmp = New-Object System.Drawing.Bitmap($script:w, $script:h)
  $g = [System.Drawing.Graphics]::FromImage($bmp)
  $g.CopyFromScreen($script:left, $script:top, 0, 0, (New-Object System.Drawing.Size($script:w, $script:h)))
  $g.Dispose()
  $path = Join-Path $OutDir $name
  $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
  $bmp.Dispose()
}
function ClickAt([int]$x, [int]$y) {
  [void][XgcMouse]::SetCursorPos($x, $y); Start-Sleep -Milliseconds 120
  [XgcMouse]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 80
  [XgcMouse]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 150
}
$p = Start-Process -FilePath $Exe -ArgumentList @($Project) -PassThru
$deadline = (Get-Date).AddSeconds(30); $hwnd = [IntPtr]::Zero
while ((Get-Date) -lt $deadline) {
  Start-Sleep -Milliseconds 300; $p.Refresh()
  if ($p.HasExited) { break }
  if ($p.MainWindowHandle -ne [IntPtr]::Zero) {
    $c = New-Object XgcMouse+RECT
    if ([XgcMouse]::GetWindowRect($p.MainWindowHandle, [ref]$c)) {
      if (($c.Right-$c.Left) -ge 600 -and ($c.Bottom-$c.Top) -ge 400 -and $p.MainWindowTitle -match 'XGC Editor') { $hwnd = $p.MainWindowHandle; break }
    }
  }
}
if ($hwnd -eq [IntPtr]::Zero) { if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force }; throw 'no window' }
[void][XgcMouse]::SetWindowPos($hwnd, [IntPtr]::Zero, 0, 120, 0, 0, 0x0005)
[void][XgcMouse]::ShowWindow($hwnd, 9); [void][XgcMouse]::SetForegroundWindow($hwnd)
Start-Sleep -Seconds 7
$p.Refresh()
$rc = New-Object XgcMouse+RECT
[void][XgcMouse]::GetWindowRect($hwnd, [ref]$rc)
$script:left=$rc.Left; $script:top=$rc.Top; $script:w=$rc.Right-$rc.Left; $script:h=$rc.Bottom-$rc.Top
# 激活窗口后点选 5 DockPostB 行（局部 60,284）
ClickAt ($script:left+600) ($script:top+15)
Start-Sleep -Milliseconds 300
ClickAt ($script:left+60) ($script:top+284)
Start-Sleep -Milliseconds 900
Capture 'selected.png'
if ($Drag) {
  $hx = $script:left + [int]$HandleX; $hy = $script:top + [int]$HandleY
  [void][XgcMouse]::SetCursorPos($hx, $hy); Start-Sleep -Milliseconds 200
  [XgcMouse]::mouse_event(0x0002, 0, 0, 0, [UIntPtr]::Zero); Start-Sleep -Milliseconds 150
  for ($i=1; $i -le 12; $i++) {
    [void][XgcMouse]::SetCursorPos(($hx + [int]($DragX*$i/12)), ($hy + [int]($DragY*$i/12)))
    Start-Sleep -Milliseconds 45
  }
  Start-Sleep -Milliseconds 250
  [XgcMouse]::mouse_event(0x0004, 0, 0, 0, [UIntPtr]::Zero)
  Start-Sleep -Milliseconds 700
  Capture 'dragged.png'
  # 点 Save（局部 676,41）：拖拽后第一次点按可能只被当成激活，点两次确保保存
  ClickAt ($script:left+676) ($script:top+41)
  Start-Sleep -Milliseconds 800
  ClickAt ($script:left+676) ($script:top+41)
  Start-Sleep -Milliseconds 1200
  Capture 'saved.png'
} elseif ($ProbeSave) {
  ClickAt ($script:left+676) ($script:top+41)
  Start-Sleep -Milliseconds 1200
  Capture 'saved.png'
}
$p.Refresh()
$info = [ordered]@{ pid=$p.Id; rect=@{left=$script:left;top=$script:top;width=$script:w;height=$script:h}; exited=$p.HasExited; captures=@('selected.png') }
if ($Drag) { $info.captures += @('dragged.png','saved.png') }
if ($ProbeSave) { $info.captures += @('saved.png') }
if (-not $p.HasExited) { Stop-Process -Id $p.Id -Force; Start-Sleep -Milliseconds 400 }
$info | ConvertTo-Json -Depth 5 | Set-Content -Encoding UTF8 (Join-Path $OutDir 'mouse.json')
$info | ConvertTo-Json -Depth 5
