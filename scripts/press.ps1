param(
    [string]$Exe = (Join-Path (Split-Path $PSScriptRoot -Parent) "target\debug\oryn.exe"),
    [string]$Out = (Join-Path $env:TEMP "oryn-press"),
    [string[]]$Only = @(),
    [string[]]$Start = @()
)
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms
Add-Type @"
using System;
using System.Runtime.InteropServices;
public class P {
  [StructLayout(LayoutKind.Sequential)] public struct Pt { public int X, Y; }
  [DllImport("user32.dll")] public static extern bool ClientToScreen(IntPtr h, ref Pt p);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr h, uint m, IntPtr w, IntPtr l);
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr h, int x, int y, int w, int ht, bool r);
  [DllImport("user32.dll")] public static extern uint MapVirtualKey(uint c, uint t);
  [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr h, IntPtr p);
  [DllImport("kernel32.dll")] public static extern uint GetCurrentThreadId();
  [DllImport("user32.dll")] public static extern bool AttachThreadInput(uint a, uint b, bool f);
  [DllImport("user32.dll")] public static extern bool GetKeyboardState(byte[] s);
  [DllImport("user32.dll")] public static extern bool SetKeyboardState(byte[] s);
}
"@
[P]::SetProcessDPIAware() | Out-Null

$Exe = [IO.Path]::GetFullPath($Exe)
$Out = [IO.Path]::GetFullPath($Out)
if (-not (Test-Path $Exe)) { Write-Output "MISSING|exe|$Exe"; exit 1 }
if ((Test-Path $Out) -and @(Get-ChildItem -Force $Out).Count -gt 0 -and -not (Test-Path (Join-Path $Out "oryn-press.txt"))) { Write-Output "REFUSED|$Out has other files in it, give an empty or a new folder"; exit 1 }
$files = Join-Path $Out "files"
$dirs = @((Join-Path $files "left"), (Join-Path $files "right"))
$data = Join-Path $Out "data"
$mark = Join-Path $Out "oryn-press.txt"
$private = @("Home", "Desktop", "Documents", "Downloads", "Trash")
$never = @("Eject*")
$all = @("Button", "Hyperlink", "TabItem", "CheckBox")
$more = @{ click = "More options"; settle = 700 }
$down = @(@{ key = 40; settle = 150 }, @{ key = 40; settle = 300 })

$starts = [ordered]@{
    main     = @{ prepare = $down; kinds = $all }
    file     = @{ prepare = $down + @(@{ right = "notes.txt*"; settle = 700 }); kinds = @("MenuItem") }
    folder   = @{ prepare = @(@{ key = 40; settle = 300 }, @{ right = "Folder album*"; settle = 700 }); kinds = @("MenuItem") }
    empty    = @{ prepare = @(@{ right = "Files in *left"; settle = 700 }); kinds = @("MenuItem") }
    more     = @{ prepare = $down + @($more); kinds = @("MenuItem") }
    settings = @{
        prepare = @(@{ click = "Settings"; settle = 1000 })
        kinds   = @("Button", "CheckBox", "RadioButton", "Slider", "TabItem")
        names   = @("Move to Trash", "Verify after copy", "Dual pane", "Sidebar", "Start on Home", "Measure folder sizes", "Show Dimensions column", "Show Length column", "Open folders while dragging", "Check for updates", "Short", "Normal", "Long", "Editor")
        scroll  = @{ x = 640; y = 450; top = 60; bottom = 690 }
    }
}

$env:ORYN_NO_UPDATE_CHECK = "1"
$env:ORYN_DATA_DIR = $data
$script:p = $null
$script:h = [IntPtr]::Zero
$script:cfg = $null
$script:pics = $null
$script:bad = $false
$script:ready = $false

function Stop-App {
    if ($script:p) {
        Stop-Process -Id $script:p.Id -Force -ErrorAction SilentlyContinue
        $script:p.WaitForExit(5000) | Out-Null
        $script:p = $null
    }
    Start-Sleep -Milliseconds 600
}
function Nodes {
    $root = [System.Windows.Automation.AutomationElement]::FromHandle($script:h)
    $cr = New-Object System.Windows.Automation.CacheRequest
    foreach ($q in "NameProperty", "ControlTypeProperty", "BoundingRectangleProperty", "IsEnabledProperty") { $cr.Add([System.Windows.Automation.AutomationElement]::$q) }
    $a = $cr.Activate()
    $found = $root.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
    $a.Dispose()
    $seen = @{}
    foreach ($e in $found) {
        $k = $e.Cached.ControlType.ProgrammaticName.Replace("ControlType.", "")
        $n = $e.Cached.Name
        $b = $e.Cached.BoundingRectangle
        $id = "$k|$n"
        $seen[$id] = 1 + [int]$seen[$id]
        [pscustomobject]@{ Kind = $k; Name = $n; Key = "$id|" + $seen[$id]; X = $b.X; Y = $b.Y; W = $b.Width; H = $b.Height; On = $e.Cached.IsEnabled }
    }
}
function Wait-Nodes($min) { for ($i = 0; $i -lt 60; $i++) { $x = @(Nodes); if ($x.Count -ge $min) { return $x }; Start-Sleep -Milliseconds 150 }; return $x }
function Pack-Point($x, $y) { [IntPtr](([int]$y -shl 16) -bor ([int]$x -band 0xFFFF)) }
function Send-Key($vk, $mods) {
    $tid = [P]::GetWindowThreadProcessId($script:h, [IntPtr]::Zero); $me = [P]::GetCurrentThreadId()
    if ($mods) { [P]::AttachThreadInput($me, $tid, $true) | Out-Null; $s = New-Object byte[] 256; [P]::GetKeyboardState($s) | Out-Null; foreach ($m in $mods) { $s[@{ctrl = 0x11; shift = 0x10; alt = 0x12 }[$m]] = 0x80 }; [P]::SetKeyboardState($s) | Out-Null }
    $sc = [P]::MapVirtualKey($vk, 0)
    [P]::PostMessage($script:h, 0x0100, [IntPtr]$vk, [IntPtr](1 -bor ($sc -shl 16))) | Out-Null; Start-Sleep -Milliseconds 40
    [P]::PostMessage($script:h, 0x0101, [IntPtr]$vk, [IntPtr]([int64]1 -bor ([int64]$sc -shl 16) -bor 0xC0000000L)) | Out-Null; Start-Sleep -Milliseconds 220
    if ($mods) { foreach ($m in $mods) { $s[@{ctrl = 0x11; shift = 0x10; alt = 0x12 }[$m]] = 0 }; [P]::SetKeyboardState($s) | Out-Null; [P]::AttachThreadInput($me, $tid, $false) | Out-Null }
}
function Mouse($x, $y, $button) {
    $o = New-Object P+Pt; [P]::ClientToScreen($script:h, [ref]$o) | Out-Null
    $l = Pack-Point ($x - $o.X) ($y - $o.Y)
    [P]::PostMessage($script:h, 0x0200, [IntPtr]0, $l) | Out-Null
    if ($button -eq "left") { Start-Sleep -Milliseconds 120; [P]::PostMessage($script:h, 0x0201, [IntPtr]1, $l) | Out-Null; Start-Sleep -Milliseconds 40; [P]::PostMessage($script:h, 0x0202, [IntPtr]0, $l) | Out-Null }
    if ($button -eq "right") { Start-Sleep -Milliseconds 120; [P]::PostMessage($script:h, 0x0204, [IntPtr]2, $l) | Out-Null; Start-Sleep -Milliseconds 40; [P]::PostMessage($script:h, 0x0205, [IntPtr]0, $l) | Out-Null }
}
function Wheel($x, $y, $delta) { [P]::PostMessage($script:h, 0x020A, [IntPtr]([int64]$delta -shl 16), (Pack-Point $x $y)) | Out-Null; Start-Sleep -Milliseconds 600 }
function Into-View($key) {
    $s = $script:cfg.scroll
    for ($i = 0; $i -lt 40; $i++) {
        $e = @(Nodes | Where-Object { $_.Key -eq $key })[0]
        if (-not $e) { return $null }
        $mid = $e.Y + $e.H / 2
        if ($mid -gt $s.top -and $mid -lt $s.bottom) { return $e }
        if ($mid -ge $s.bottom) { Wheel $s.x $s.y -120 } else { Wheel $s.x $s.y 120 }
    }
    return $null
}
function Prepare-Target($like) {
    $n = @(Nodes | Where-Object { $_.Name -like $like })[0]
    if (-not $n) { Write-Host "$like|MISSING|not found while preparing"; $script:bad = $true; $script:ready = $false }
    return $n
}
function Shot($name) {
    $f = Join-Path $script:pics "$name.png"
    $err = Join-Path $script:pics "$name.err"
    New-Item -ItemType File -Force (Join-Path $script:pics "$name.want") | Out-Null
    for ($i = 0; $i -lt 100; $i++) {
        if (Test-Path $f) { return }
        if (Test-Path $err) { break }
        Start-Sleep -Milliseconds 40
    }
    $why = "none after 4 seconds"
    if (Test-Path $err) { $why = [IO.File]::ReadAllText($err) }
    Write-Output "$name|NO PICTURE|$why"
    $script:bad = $true
}
function Make-Files {
    Remove-Item -Recurse -Force $files -ErrorAction SilentlyContinue
    New-Item -ItemType Directory -Force (Join-Path $dirs[0] "album"), $dirs[1] | Out-Null
    [IO.File]::WriteAllText((Join-Path $dirs[0] "notes.txt"), "one`ntwo`nthree")
    [IO.File]::WriteAllText((Join-Path $dirs[0] "readme.md"), "# Title")
    [IO.File]::WriteAllText((Join-Path $dirs[0] "album\inner.txt"), "x")
    [IO.File]::WriteAllText((Join-Path $dirs[1] "other.txt"), "y")
}
function Start-App {
    Stop-App
    Remove-Item -Recurse -Force $data -ErrorAction SilentlyContinue
    Make-Files
    $script:p = Start-Process $Exe -ArgumentList @($dirs | ForEach-Object { "`"$_`"" }) -PassThru
    for ($i = 0; $i -lt 400; $i++) { $script:p.Refresh(); if ($script:p.MainWindowHandle -ne 0) { break }; Start-Sleep -Milliseconds 40 }
    $script:h = $script:p.MainWindowHandle
    [P]::MoveWindow($script:h, 0, 0, 1300, 820, $true) | Out-Null
    $script:ready = @(Wait-Nodes 60 | Where-Object { $_.Key -eq "Button|Settings|1" }).Count -eq 1
    if (-not $script:ready) { Write-Output "NOT READY|the window shows no buttons"; $script:bad = $true; return }
    Start-Sleep -Milliseconds 500
    foreach ($s in $script:cfg.prepare) {
        if ($s.key) { Send-Key $s.key $s.mods }
        if ($s.right) { $n = Prepare-Target $s.right; if (-not $n) { return }; Mouse ($n.X + 40) ($n.Y + $n.H / 2) "right" }
        if ($s.click) { $n = Prepare-Target $s.click; if (-not $n) { return }; Mouse ($n.X + $n.W / 2) ($n.Y + $n.H / 2) "left" }
        if ($s.settle) { Start-Sleep -Milliseconds $s.settle }
    }
}
function Own-Clipboard {
    $root = $files.TrimEnd("\") + "\"
    try { $list = @([System.Windows.Forms.Clipboard]::GetFileDropList()) } catch { return $false }
    if ($list.Count -eq 0) { return $false }
    return @($list | Where-Object { -not $_.StartsWith($root, [StringComparison]::OrdinalIgnoreCase) }).Count -eq 0
}
function Wanted($name, $list) {
    if ($list.Count -eq 0) { return $true }
    return @($list | Where-Object { $name -like $_ }).Count -gt 0
}

New-Item -ItemType Directory -Force $Out | Out-Null
New-Item -ItemType File -Force $mark | Out-Null
try {
    foreach ($name in $starts.Keys) {
        if ($Start.Count -gt 0 -and $Start -notcontains $name) { continue }
        $script:cfg = $starts[$name]
        $script:pics = Join-Path $Out $name
        Remove-Item -Recurse -Force $script:pics -ErrorAction SilentlyContinue
        New-Item -ItemType Directory -Force $script:pics | Out-Null
        $env:ORYN_PICTURE_DIR = $script:pics
        Write-Output "start|$name"
        Start-App
        if (-not $script:ready) { continue }
        $list = @(Nodes | Where-Object { $script:cfg.kinds -contains $_.Kind -and $_.W -gt 0 -and $_.H -gt 0 -and $_.Name -ne "" })
        $list = @($list | Where-Object { $t = $_.Name; @($never | Where-Object { $t -like $_ }).Count -eq 0 })
        if ($script:cfg.names) { $list = @($list | Where-Object { Wanted $_.Name $script:cfg.names }) }
        if ($Only.Count -gt 0) { $list = @($list | Where-Object { Wanted $_.Name $Only }) }
        Shot "000-start"
        Write-Output ("count=" + $list.Count)
        $n = 0
        foreach ($t in $list) {
            $n++
            Start-App
            if (-not $script:ready) { continue }
            $e = @(Nodes | Where-Object { $_.Key -eq $t.Key })[0]
            if ($script:cfg.scroll -and $e) { $e = Into-View $t.Key }
            $id = "{0:d3}" -f $n
            if (-not $e) { Write-Output "$id|MISSING|$($t.Key)"; $script:bad = $true; continue }
            if ($t.Name -like "Paste*" -and -not (Own-Clipboard)) { Write-Output "$id|SKIPPED|$($t.Key)|the clipboard holds something else"; continue }
            $secret = $private -contains $t.Name
            Mouse ($e.X + $e.W / 2) ($e.Y + $e.H / 2) "none"
            Start-Sleep -Milliseconds 700
            $b = @(Nodes | ForEach-Object { $_.Key + "|" + $_.On })
            if (-not $secret) { Shot "$id-a" }
            if ($t.Name -like "Paste*" -and -not (Own-Clipboard)) { Write-Output "$id|SKIPPED|$($t.Key)|the clipboard holds something else"; continue }
            Mouse ($e.X + $e.W / 2) ($e.Y + $e.H / 2) "left"
            Start-Sleep -Milliseconds 1100
            $script:p.Refresh()
            if ($script:p.HasExited) { Write-Output "$id|ENDED|$($t.Key)"; $script:bad = $true; continue }
            $a = @(Nodes | ForEach-Object { $_.Key + "|" + $_.On })
            if (-not $secret) { Shot "$id-b" }
            $d = @(Compare-Object $b $a)
            $plus = @($d | Where-Object { $_.SideIndicator -eq "=>" } | ForEach-Object { $_.InputObject.Split("|")[0] + ":" + $_.InputObject.Split("|")[1] })
            $minus = @($d | Where-Object { $_.SideIndicator -eq "<=" } | ForEach-Object { $_.InputObject.Split("|")[0] + ":" + $_.InputObject.Split("|")[1] })
            if ($secret) { Write-Output "$id|private|$($t.Key)|plus $($plus.Count) minus $($minus.Count)"; continue }
            if ($d.Count -eq 0) { Write-Output "$id|nothing changed|$($t.Key)"; continue }
            Write-Output ("$id|changed|$($t.Key)|+ " + (($plus | Select-Object -First 6) -join "; ") + " ($($plus.Count)) - " + (($minus | Select-Object -First 4) -join "; ") + " ($($minus.Count))")
        }
    }
}
finally {
    Stop-App
}
if ($script:bad) { exit 1 }
exit 0
