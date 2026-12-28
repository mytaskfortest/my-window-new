# Opens a real session from this PC to itself, once drawn by the graphics card and once by
# the CPU, and fails if the remote screen stays black. CI machines have no graphics card,
# so the CPU times below only show that both ways work, not which one is faster.
param([string]$App = ".\Release\MyWindow.exe", [string]$Out = "session-test")

$ErrorActionPreference = "Stop"
if (-not $env:CI) { throw "This replaces and deletes the settings of My Window, so it runs only on CI" }
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -ReferencedAssemblies System.Drawing @"
using System; using System.Drawing; using System.Runtime.InteropServices;
public static class Win {
  [StructLayout(LayoutKind.Sequential)] public struct RECT { public int L, T, R, B; }
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr h, out RECT r);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int t, uint f);
}
"@
$App = (Resolve-Path $App).Path
New-Item -ItemType Directory -Force $Out | Out-Null
$Out = (Resolve-Path $Out).Path
$config = "$env:APPDATA\MyWindow\config"
New-Item -ItemType Directory -Force $config | Out-Null
$password = "ci-" + [guid]::NewGuid().ToString("N")
Set-Content "$config\MyWindow.toml" "password = '$password'"
Set-Content "$config\MyWindow2.toml" "[options]`ndirect-server = 'Y'`ncustom-rendezvous-server = '127.0.0.1'"

function Save-Screen([string]$path, $rect) {
    $b = New-Object Drawing.Bitmap ($rect.R - $rect.L), ($rect.B - $rect.T)
    $g = [Drawing.Graphics]::FromImage($b)
    $g.CopyFromScreen($rect.L, $rect.T, 0, 0, $b.Size)
    $b.Save($path); $g.Dispose()
    return $b
}

$owner = Start-Process $App -PassThru
Start-Sleep 12
# Something that keeps moving, so frames keep coming.
$moving = Start-Process powershell -PassThru -ArgumentList '-NoProfile', '-Command', 'while(1){ Write-Host (Get-Random) -BackgroundColor (Get-Random -Max 15); Start-Sleep -m 20 }'
$failed = $false
foreach ($mode in "gpu", "cpu") {
    $value = if ($mode -eq "gpu") { "Y" } else { "N" }
    Set-Content "$config\MyWindow_local.toml" "[options]`nsession-gpu-drawing = '$value'"
    $session = Start-Process $App -PassThru -ArgumentList "--connect", "127.0.0.1:21118", $password
    Start-Sleep 12
    $session.Refresh()
    $handle = $session.MainWindowHandle
    [void][Win]::SetWindowPos($handle, [IntPtr](-1), 0, 0, 0, 0, 0x43)
    $before = $session.TotalProcessorTime.TotalSeconds
    Start-Sleep 10
    $session.Refresh()
    $used = $session.TotalProcessorTime.TotalSeconds - $before
    $r = New-Object Win+RECT
    [void][Win]::GetWindowRect($handle, [ref]$r)
    if ($session.HasExited -or $handle -eq 0 -or $r.R - $r.L -lt 100) { Write-Host "${mode}: no session window"; $failed = $true; continue }
    $b = Save-Screen "$Out\$mode.png" $r
    # Below the toolbar, a session that works has many colours. A black or an error one has few.
    $colours = @{}
    for ($x = 10; $x -lt $b.Width - 10; $x += 6) { for ($y = 60; $y -lt $b.Height - 10; $y += 6) { $colours[$b.GetPixel($x, $y).ToArgb()] = 1 } }
    Write-Host ("{0}: {1}x{2}, {3} colours, {4:n1}% of one CPU core, {5:n0} MB" -f $mode, $b.Width, $b.Height, $colours.Count, ($used * 10), ($session.WorkingSet64 / 1MB))
    if ($colours.Count -lt 40) { $failed = $true }
    $small = New-Object Drawing.Bitmap $b, 640, ([int](640 * $b.Height / $b.Width))
    $m = New-Object IO.MemoryStream; $small.Save($m, [Drawing.Imaging.ImageFormat]::Jpeg)
    Write-Host "PICTURE-$mode $([Convert]::ToBase64String($m.ToArray()))"
    $session | Stop-Process -Force
    Start-Sleep 3
}
$s = [Windows.Forms.Screen]::PrimaryScreen.Bounds
$all = New-Object Win+RECT; $all.R = $s.Width; $all.B = $s.Height
[void](Save-Screen "$Out\screen.png" $all)
Get-ChildItem "$env:APPDATA\MyWindow\log" -Recurse -Filter *.log -ErrorAction SilentlyContinue | ForEach-Object {
    Select-String $_.FullName -Pattern "ERROR", "graphics" | Select-Object -Last 8 | ForEach-Object { Write-Host $_.Line }
}
$moving, $owner | Stop-Process -Force -ErrorAction SilentlyContinue
Get-Process MyWindow -ErrorAction SilentlyContinue | Stop-Process -Force
Remove-Item -Recurse -Force "$env:APPDATA\MyWindow"
if ($failed) { throw "A session was not drawn" }
