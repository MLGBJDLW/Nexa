# Opt-in interactive test. Requires an idle desktop and no running PowerPoint.
# The presentation stays in memory. Only the synthetic PNG and control files
# are written to a new private temporary directory.
param([string]$TestBinary)
$ErrorActionPreference = 'Stop'
function Assert-NexaSlidesIdle {
    if (Get-Process -Name POWERPNT -ErrorAction SilentlyContinue) {
        throw 'PowerPoint is already running. No test presentation created.'
    }
}
Assert-NexaSlidesIdle
if (!$TestBinary) {
    $root = Split-Path -Parent $PSScriptRoot
    $artifacts = & cargo test --manifest-path (Join-Path $root 'Cargo.toml') -p nexa-core --no-default-features --features host-tools --test windows_nexa_desktop --no-run --message-format=json
    if ($LASTEXITCODE -ne 0) { throw 'Could not build the desktop integration tests.' }
    $TestBinary = $artifacts | ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.target.name -eq 'windows_nexa_desktop' -and $_.executable } |
        Select-Object -Last 1 -ExpandProperty executable
}
$TestBinary = (Resolve-Path -LiteralPath $TestBinary).Path
$case = 'slides_flow::guide_then_take_over_picture'
if (!(& $TestBinary --list --ignored | Select-String -SimpleMatch $case)) {
    throw 'Missing slides flow test.'
}
Add-Type -AssemblyName System.Drawing
if (!('NexaSlidesWindow' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class NexaSlidesWindow {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll")] public static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);
}
'@
}
$name = 'NexaSlides' + [guid]::NewGuid().ToString('N')
$dir = Join-Path ([IO.Path]::GetTempPath()) $name
$png = Join-Path $dir 'pattern.png'
$prior = $env:NEXA_SLIDES_FIXTURE
$app = $deck = $window = $slide = $picture = $runner = $owner = $null
$owned = $false

function Assert-NexaSlidesTarget {
    $running = @(Get-Process -Name POWERPNT -ErrorAction SilentlyContinue)
    if ([NexaSlidesWindow]::GetForegroundWindow() -ne $handle) {
        [uint32]$front = 0
        [void][NexaSlidesWindow]::GetWindowThreadProcessId([NexaSlidesWindow]::GetForegroundWindow(), [ref]$front)
        if ($front -eq $owner.Id) { throw 'PowerPoint has a second window or modal in the foreground.' }
        throw 'PowerPoint was not foreground. Another application has focus.'
    }
    if ($app.Presentations.Count -ne 1 -or $deck.Path -or $app.ProtectedViewWindows.Count -ne 0) {
        throw 'PowerPoint did not confirm a single unsaved editable presentation.'
    }
    if ($window.View.Slide.SlideID -ne $slide.SlideID -or $app.ActiveWindow.View.Slide.SlideID -ne $slide.SlideID) {
        throw 'PowerPoint did not confirm the active slide.'
    }
    if (!$owned -or $owner.HasExited -or $running.Count -ne 1 -or $running[0].Id -ne $owner.Id -or
        $app.Presentations.Count -ne 1 -or $app.ProtectedViewWindows.Count -ne 0 -or
        $deck.Path -or $deck.Windows.Count -ne 1 -or $deck.Slides.Count -ne 1 -or
        $slide.Shapes.Count -ne 1 -or $slide.Shapes.Item(1).Name -cne $name -or
        $app.ActivePresentation.Name -ne $deck.Name -or $app.ActiveWindow.View.Slide.SlideID -ne $slide.SlideID -or
        [NexaSlidesWindow]::GetForegroundWindow() -ne $handle) {
        throw 'PowerPoint lost the isolated presentation or foreground. No further input authorized.'
    }
}

New-Item -ItemType Directory -Path $dir | Out-Null
try {
    $bitmap = [System.Drawing.Bitmap]::new(800, 480)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    try {
        $colors = @('E12F58','0FB184','2D51CF','F6B71E')
        for ($i = 0; $i -lt 4; $i++) {
            $brush = [System.Drawing.SolidBrush]::new([System.Drawing.ColorTranslator]::FromHtml('#' + $colors[$i]))
            try { $graphics.FillRectangle($brush, ($i % 2) * 400, ($i -shr 1) * 240, 400, 240) }
            finally { $brush.Dispose() }
        }
        $bitmap.Save($png, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $graphics.Dispose()
        $bitmap.Dispose()
    }
    Assert-NexaSlidesIdle
    $started = [DateTime]::UtcNow.ToFileTimeUtc()
    $app = New-Object -ComObject PowerPoint.Application
    $running = @(Get-Process -Name POWERPNT -ErrorAction Stop)
    if ($running.Count -ne 1 -or $running[0].StartTime.ToFileTimeUtc() -lt $started -or
        $app.Presentations.Count -ne 0 -or $app.ProtectedViewWindows.Count -ne 0) {
        throw 'The new presentation cannot be isolated.'
    }
    $owner = $running[0]
    $owned = $true
    $deck = $app.Presentations.Add(-1)
    $slide = $deck.Slides.Add(1,12)
    $w = $deck.PageSetup.SlideWidth
    $h = $deck.PageSetup.SlideHeight
    $picture = $slide.Shapes.AddPicture($png,0,-1,($w * 0.23),($h * 0.23),($w * 0.54),($h * 0.54))
    $picture.Name = $name
    $window = $deck.Windows.Item(1)
    $window.WindowState = 3
    $app.Activate()
    $window.Activate()
    $window.View.GotoSlide(1)
    if ($window.Selection.Type -ge 2) { $window.Selection.Unselect() }
    Start-Sleep -Milliseconds 650
    # PowerPoint's DocumentWindow.HWND may be unavailable to late-bound
    # PowerShell. Only accept the sole new process's active main window.
    # The Rust side also verifies PPTFrameClass and the process start time.
    $deadline = [DateTime]::UtcNow.AddSeconds(3)
    $owner.Refresh()
    if ($owner.MainWindowHandle -ne [IntPtr]::Zero) { [void][NexaSlidesWindow]::SetForegroundWindow($owner.MainWindowHandle) }
    do {
        $owner.Refresh()
        $handle = $owner.MainWindowHandle
        if ($handle -ne [IntPtr]::Zero -and [NexaSlidesWindow]::GetForegroundWindow() -eq $handle) {break}
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $deadline)
    [uint32]$ownerId = 0
    [void][NexaSlidesWindow]::GetWindowThreadProcessId($handle, [ref]$ownerId)
    if ($handle -eq [IntPtr]::Zero -or $ownerId -ne $owner.Id) { throw 'Wrong PowerPoint window.' }
    Assert-NexaSlidesTarget
    $selection = $window.Selection.Type
    if ($selection -ge 2) { throw 'Picture already selected before test.' }
    $target = "$($handle.ToInt64()) $ownerId $($owner.StartTime.ToFileTimeUtc())"
    Set-Content -LiteralPath (Join-Path $dir 'target') -Value $target -Encoding ascii
    $env:NEXA_SLIDES_FIXTURE = $dir
    $runner = Start-Process -FilePath $TestBinary -WorkingDirectory $dir -WindowStyle Hidden -PassThru -ArgumentList @('--ignored','--exact',$case,'--nocapture') -RedirectStandardOutput (Join-Path $dir 'out') -RedirectStandardError (Join-Path $dir 'err')
    $watch = [Diagnostics.Stopwatch]::StartNew()
    $guided = $false
    while (!$runner.HasExited) {
        if ($watch.Elapsed.TotalSeconds -gt 45) { throw 'Slides verification timed out.' }
        if (!$guided -and (Test-Path -LiteralPath (Join-Path $dir 'guided'))) {
            Assert-NexaSlidesTarget
            if ($window.Selection.Type -ne $selection) { throw 'The guide changed selection.' }
            $guided = $true
            Set-Content -LiteralPath (Join-Path $dir 'takeover') -Value 'select picture' -Encoding ascii
        }
        Start-Sleep -Milliseconds 60
    }
    $runner.WaitForExit()
    Get-Content -LiteralPath (Join-Path $dir 'out')
    if ($runner.ExitCode -ne 0 -or !$guided) {
        Get-Content -LiteralPath (Join-Path $dir 'err')
        throw 'Slides flow failed.'
    }
    Assert-NexaSlidesTarget
    if ($window.Selection.Type -ne 2 -or $window.Selection.ShapeRange.Count -ne 1 -or
        $window.Selection.ShapeRange.Item(1).Name -cne $name -or $window.Selection.ShapeRange.Item(1).Id -ne $picture.Id) {
        throw 'The single test picture was not selected.'
    }
    Write-Output 'PowerPoint confirmed an unchanged selection during guidance and the intended picture after handoff.'
} finally {
    $env:NEXA_SLIDES_FIXTURE = $prior
    if ($runner -and !$runner.HasExited) {
        Set-Content -LiteralPath (Join-Path $dir 'stop') -Value 'stop' -Encoding ascii
        if (!$runner.WaitForExit(3000)) { $runner.Kill(); $runner.WaitForExit() }
    }
    try {
        if ($owned -and !$owner.HasExited) {
            if ($deck -and !$deck.Path -and $deck.Slides.Count -le 1 -and
                (!$slide -or $slide.Shapes.Count -eq 0 -or
                    ($slide.Shapes.Count -eq 1 -and $slide.Shapes.Item(1).Id -eq $picture.Id))) {
                # Suppress the save prompt only on our own in-memory object.
                $deck.Saved = -1
                $deck.Close()
            }
            if ($app.Presentations.Count -eq 0 -and $app.ProtectedViewWindows.Count -eq 0) {
                $app.Quit()
            }
        }
    } finally {
        foreach ($obj in $picture,$slide,$window,$deck,$app) {
            if ($obj -and [Runtime.InteropServices.Marshal]::IsComObject($obj)) {
                [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($obj)
            }
        }
        if ((Get-Item -LiteralPath $dir).FullName -eq [IO.Path]::GetFullPath($dir)) {
            foreach ($file in 'pattern.png','target','guided','takeover','stop','out','err') {
                $item = Join-Path $dir $file
                if (Test-Path -LiteralPath $item -PathType Leaf) { Remove-Item -LiteralPath $item }
            }
            if (!(Get-ChildItem -LiteralPath $dir -Force)) { Remove-Item -LiteralPath $dir }
        }
    }
}
