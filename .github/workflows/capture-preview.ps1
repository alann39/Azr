$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

Add-Type @"
using System;
using System.Runtime.InteropServices;

public static class AzrCap {
    [DllImport("user32.dll")]
    public static extern IntPtr GetDC(IntPtr hWnd);

    [DllImport("user32.dll")]
    public static extern int ReleaseDC(IntPtr hWnd, IntPtr hDC);

    [DllImport("gdi32.dll")]
    public static extern bool BitBlt(
        IntPtr hdcDest, int xDest, int yDest, int wDest, int hDest,
        IntPtr hdcSrc, int xSrc, int ySrc, uint rop
    );
}
"@

Write-Output ("UserInteractive=" + [Environment]::UserInteractive)
$screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
Write-Output ("ScreenBounds=" + $screen.ToString())

$exeItem = Get-ChildItem -Path 'dist' -Filter 'azr.exe' -Recurse -ErrorAction SilentlyContinue | Select-Object -First 1
if (-not $exeItem) {
    $exeItem = Get-Item 'target\release\azr.exe' -ErrorAction Stop
}
$exePath = $exeItem.FullName
Write-Output ("UsingExe=" + $exePath)

$outDir = Join-Path $PWD 'dist\previews'
New-Item -ItemType Directory -Force $outDir | Out-Null

$cx = [int]($screen.X + $screen.Width / 2)

$bg = New-Object System.Windows.Forms.Form
$bg.FormBorderStyle = [System.Windows.Forms.FormBorderStyle]::None
$bg.ShowInTaskbar = $false
$bg.TopMost = $false
$bg.StartPosition = [System.Windows.Forms.FormStartPosition]::Manual
$bg.Bounds = New-Object System.Drawing.Rectangle(($cx - 340), $screen.Y, 680, 280)
$bg.Add_Paint({
    param($sender, $e)
    $rect = $sender.ClientRectangle
    $brush = New-Object System.Drawing.Drawing2D.LinearGradientBrush(
        $rect,
        [System.Drawing.Color]::FromArgb(255, 22, 34, 56),
        [System.Drawing.Color]::FromArgb(255, 42, 62, 92),
        90.0
    )
    $e.Graphics.FillRectangle($brush, $rect)
    $brush.Dispose()
})
$bg.Show()
[System.Windows.Forms.Application]::DoEvents()

function Wait-Pump([int]$ms) {
    $elapsed = 0
    while ($elapsed -lt $ms) {
        [System.Windows.Forms.Application]::DoEvents()
        $step = [Math]::Min(30, $ms - $elapsed)
        Start-Sleep -Milliseconds $step
        $elapsed += $step
    }
}

function Capture-Region([int]$x, [int]$y, [int]$w, [int]$h, [string]$path) {
    $bmp = New-Object System.Drawing.Bitmap($w, $h, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $hdcDst = $g.GetHdc()
    $hdcSrc = [AzrCap]::GetDC([IntPtr]::Zero)
    $ok = [AzrCap]::BitBlt($hdcDst, 0, 0, $w, $h, $hdcSrc, $x, $y, 0x40CC0020)
    [void][AzrCap]::ReleaseDC([IntPtr]::Zero, $hdcSrc)
    $g.ReleaseHdc($hdcDst)
    $g.Dispose()
    if (-not $ok) {
        $g2 = [System.Drawing.Graphics]::FromImage($bmp)
        $g2.CopyFromScreen($x, $y, 0, 0, (New-Object System.Drawing.Size($w, $h)))
        $g2.Dispose()
    }
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)

    $uniq = New-Object 'System.Collections.Generic.HashSet[int]'
    for ($py = 4; $py -lt $h; $py += 8) {
        for ($px = 4; $px -lt $w; $px += 12) {
            [void]$uniq.Add($bmp.GetPixel($px, $py).ToArgb())
        }
    }
    $bmp.Dispose()
    $len = (Get-Item -LiteralPath $path).Length
    Write-Output ("Captured=" + $path + " bytes=" + $len + " bitblt=" + $ok + " sampled_colors=" + $uniq.Count)
}

function Run-Shot([string]$name, [string]$tabs, [string]$notes, [string]$notifEnv, [string]$openTab, [int]$waitMs, [int]$capW, [int]$capH) {
    $cfgDir = Join-Path $env:TEMP ('azr-shot-' + $name)
    if (Test-Path -LiteralPath $cfgDir) {
        Remove-Item -LiteralPath $cfgDir -Recurse -Force
    }
    New-Item -ItemType Directory -Force $cfgDir | Out-Null
    Set-Content -LiteralPath (Join-Path $cfgDir 'widgets.txt') -Value '' -Encoding UTF8
    if ($tabs) {
        Set-Content -LiteralPath (Join-Path $cfgDir 'notch_tabs.txt') -Value $tabs -Encoding UTF8
    }
    if ($notes) {
        Set-Content -LiteralPath (Join-Path $cfgDir 'notch_notes.txt') -Value $notes -Encoding UTF8
    }

    $psi = New-Object System.Diagnostics.ProcessStartInfo
    $psi.FileName = $exePath
    $psi.Arguments = '--no-dock --no-hud --keep-taskbar --island-mode always --glass solid --exit-after 6'
    $psi.UseShellExecute = $false
    $psi.EnvironmentVariables['AZR_CONFIG_DIR'] = $cfgDir
    $psi.EnvironmentVariables['AZR_NO_MEDIA'] = '1'
    if ($notifEnv) {
        $psi.EnvironmentVariables['AZR_TEST_NOTIF'] = $notifEnv
    } else {
        $psi.EnvironmentVariables.Remove('AZR_TEST_NOTIF')
    }
    if ($openTab) {
        $psi.EnvironmentVariables['AZR_OPEN_TAB'] = $openTab
    } else {
        $psi.EnvironmentVariables.Remove('AZR_OPEN_TAB')
    }

    $proc = [System.Diagnostics.Process]::Start($psi)
    try {
        Wait-Pump $waitMs
        $outPng = Join-Path $outDir ($name + '.png')
        Capture-Region ($cx - [int]($capW / 2)) $screen.Y $capW $capH $outPng
        Wait-Pump 400
    } finally {
        if (-not $proc.HasExited) {
            try { $proc.Kill() } catch {}
        }
        $proc.WaitForExit(3000) | Out-Null
        $proc.Dispose()
    }

    $logPath = Join-Path $cfgDir 'azr.log'
    if (Test-Path -LiteralPath $logPath) {
        Write-Output ("--- log " + $name + " ---")
        Get-Content -LiteralPath $logPath -Tail 12
    }
}

try {
    $notifs3 = 'WhatsApp|Raka Pratama|Meet jam 14:00 di ruang 2 ya;;Discord|#dev-infra|Windows CI build lulus semua test;;Outlook|Invoice Q4 Review|File lampiran sudah dishare'
    $sampleNotes = "# Azr Tasks & Notes`n[ ] Drag tab Tasks ke posisi depan`n[ ] Cek notifikasi masuk di Notch`n[x] Build Azr Windows CI`n---`nCatatan cepat:`nNotif tetap stay sampai dibaca / di-clear."

    Run-Shot '01-compact-notif' 'play,shelf,timer,tasks,notif' '' $notifs3 '' 2600 480 108
    Run-Shot '02-open-notif-tab' 'tasks,notif,play,shelf,timer' '' $notifs3 'notif' 3200 660 260
    Run-Shot '03-open-tasks-front' 'tasks,notif,play,shelf,timer' $sampleNotes 'WhatsApp|Dina|Jangan lupa charger laptop' 'tasks' 3200 660 260
} finally {
    $bg.Close()
    $bg.Dispose()
}
