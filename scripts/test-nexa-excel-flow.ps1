# Opt-in Windows test for a new, unsaved Excel workbook. No file is opened
# or saved. Only the Nexa computer_use test process sends keyboard input.
param([string]$TestBinary)
$ErrorActionPreference = 'Stop'
if (Get-Process -Name EXCEL -ErrorAction SilentlyContinue) { throw 'Excel is already running. Test skipped.' }
$case = 'excel_flow::select_table_and_insert_default_chart'
if (!$TestBinary) {
    $root = Split-Path -Parent $PSScriptRoot
    $build = & cargo test --manifest-path (Join-Path $root 'Cargo.toml') -p nexa-core --no-default-features --features host-tools --test windows_nexa_desktop --no-run --message-format=json
    if ($LASTEXITCODE) { throw 'Could not build desktop tests.' }
    $TestBinary = $build | ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.target.name -eq 'windows_nexa_desktop' -and $_.executable } |
        Select-Object -Last 1 -ExpandProperty executable
}
$TestBinary = (Resolve-Path -LiteralPath $TestBinary).Path
if (!(& $TestBinary --list --ignored | Select-String -SimpleMatch $case)) { throw 'Missing Excel test.' }
if (!('NexaExcelGuard' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class NexaExcelGuard {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
    [StructLayout(LayoutKind.Sequential)] struct Input {public uint size,time;}
    [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref Input input);
    public static uint LastInput() {
        Input input = new Input {size=(uint)Marshal.SizeOf(typeof(Input))};
        if(!GetLastInputInfo(ref input)) throw new InvalidOperationException("Input monitor unavailable.");
        return input.time;
    }
    [DllImport("user32.dll")] static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    public static uint Owner(IntPtr hwnd) { uint p; GetWindowThreadProcessId(hwnd, out p); return p; }
}
'@
}
$tag = 'NexaExcel' + [guid]::NewGuid().ToString('N').Substring(0,20)
$dir = Join-Path ([IO.Path]::GetTempPath()) $tag
$steps = 'initial','select','selected','insert','chart','done'
$excel = $book = $sheet = $worker = $null
$owned = $false

function Assert-NexaExcelOwner {
    $instances = @(Get-Process -Name EXCEL -ErrorAction SilentlyContinue)
    if ([NexaExcelGuard]::GetForegroundWindow() -ne $handle) {
        if ([NexaExcelGuard]::Owner([NexaExcelGuard]::GetForegroundWindow()) -eq $excelPid) {
            throw 'Excel has a different foreground window or a modal dialog. No input sent to it.'
        }
        throw 'Excel does not own the foreground. No further input will be sent.'
    }
    if ($instances.Count -ne 1 -or $instances[0].Id -ne $excelPid -or
        [NexaExcelGuard]::GetForegroundWindow() -ne $handle -or
        [NexaExcelGuard]::Owner($handle) -ne $excelPid -or [IntPtr]$excel.Hwnd -ne $handle -or
        $excel.Workbooks.Count -ne 1 -or $excel.ProtectedViewWindows.Count -ne 0 -or
        $excel.ActiveWorkbook.Name -ne $bookName -or $book.Name -ne $bookName -or
        $book.Path -or $book.ReadOnly -or $book.ProtectStructure -or $book.Worksheets.Count -ne 1 -or
        $book.Charts.Count -gt 1 -or $book.Sheets.Count -ne (1 + $book.Charts.Count) -or $sheet.Name -ne $tag -or
        $sheet.ProtectContents -or $sheet.ProtectDrawingObjects) {
        throw 'The workbook, worksheet, editability or process identity check failed.'
    }
}

function Confirm-NexaExcelStage([string]$Stage) {
    $end = [DateTime]::UtcNow.AddSeconds(5)
    do {
        Assert-NexaExcelOwner
        $charts = $book.Charts.Count
        if ($Stage -in 'chart','done') {
            if ($charts -eq 1 -and $excel.ActiveSheet.Name -eq $book.Charts.Item(1).Name -and
                $book.Charts.Item(1).SeriesCollection().Count -eq 4) { return }
        } else {
            if ($charts -ne 0 -or $excel.ActiveSheet.Name -ne $tag) { throw 'Unexpected sheet before insertion.' }
            $expected = if ($Stage -in 'initial','select') { '$A$1' } else { '$A$1:$E$5' }
            if ($excel.Selection.Address() -eq $expected) { return }
        }
        Start-Sleep -Milliseconds 40
    } while ([DateTime]::UtcNow -lt $end)
    throw "Excel did not confirm stage $Stage. No input will be replayed."
}

New-Item -ItemType Directory -Path $dir | Out-Null
try {
    if (Get-Process -Name EXCEL -ErrorAction SilentlyContinue) { throw 'Excel started during setup. Test skipped.' }
    $started = Get-Date
    $idleMarker = [NexaExcelGuard]::LastInput()
    $excel = New-Object -ComObject Excel.Application
    $excelPid = [NexaExcelGuard]::Owner([IntPtr]$excel.Hwnd)
    $process = Get-Process -Id $excelPid
    if (!$excelPid -or $process.ProcessName -ne 'EXCEL' -or $process.StartTime -lt $started -or
        $excel.Visible -or $excel.Workbooks.Count -ne 0 -or $excel.ProtectedViewWindows.Count -ne 0) {
        throw 'A private empty Excel instance is required.'
    }
    $owned = $true
    $book = $excel.Workbooks.Add(-4167) # xlWBATWorksheet, one blank sheet
    $bookName = $book.Name
    $sheet = $book.Worksheets.Item(1)
    $sheet.Name = $tag
    $values = New-Object 'object[,]' 5,5
    $headers = 'Month','Product A','Product B','Product C','Product D'
    $months = 'Jan','Feb','Mar','Apr'
    for ($i=0; $i -lt 5; $i++) { $values[0,$i] = $headers[$i] }
    for ($i=1; $i -lt 5; $i++) {
        $values[$i,0] = $months[$i-1]
        for ($j=1; $j -lt 5; $j++) { $values[$i,$j] = [double](10*$i+4*$j) }
    }
    $sheet.Range('A1:E5').Value2 = $values
    if ([NexaExcelGuard]::LastInput() -ne $idleMarker) { throw 'Input changed during Excel setup.' }
    $excel.Visible = $true
    $handle = [IntPtr]$excel.Hwnd
    $book.Activate()
    $book.Windows.Item(1).Activate()
    if ([NexaExcelGuard]::Owner($handle) -eq $excelPid -and [NexaExcelGuard]::LastInput() -eq $idleMarker) {
        [void][NexaExcelGuard]::SetForegroundWindow($handle)
    }
    $until = [DateTime]::UtcNow.AddSeconds(3)
    do {
        Start-Sleep -Milliseconds 120
        if ([NexaExcelGuard]::LastInput() -ne $idleMarker) { throw 'User input interrupted Excel setup.' }
    } while ([NexaExcelGuard]::GetForegroundWindow() -ne $handle -and [DateTime]::UtcNow -lt $until)
    Start-Sleep -Milliseconds 1450
    Assert-NexaExcelOwner
    $info = New-Object System.Diagnostics.ProcessStartInfo
    $info.FileName = $TestBinary
    $info.Arguments = "--ignored --exact $case --nocapture"
    $info.UseShellExecute = $false
    $info.CreateNoWindow = $true
    $info.RedirectStandardError = $true
    $info.RedirectStandardOutput = $true
    $info.EnvironmentVariables['NEXA_EXCEL_FIXTURE'] = $dir
    $info.EnvironmentVariables['NEXA_EXCEL_PID'] = "$excelPid"
    $info.EnvironmentVariables['NEXA_EXCEL_HWND'] = "$handle"
    $info.EnvironmentVariables['NEXA_EXCEL_NAME'] = $bookName
    $worker = [Diagnostics.Process]::Start($info)
    $out = $worker.StandardOutput.ReadToEndAsync()
    $err = $worker.StandardError.ReadToEndAsync()
    foreach ($stage in $steps) {
        $end = [DateTime]::UtcNow.AddSeconds(20)
        while (!(Test-Path -LiteralPath (Join-Path $dir "$stage.ready"))) {
            if ($worker.HasExited -or [DateTime]::UtcNow -ge $end) { throw "Test stopped before $stage." }
            if ([NexaExcelGuard]::GetForegroundWindow() -ne $handle) { throw 'Excel lost focus.' }
            Start-Sleep -Milliseconds 25
        }
        Confirm-NexaExcelStage $stage
        Assert-NexaExcelOwner
        [IO.File]::WriteAllText((Join-Path $dir "$stage.ok"), '')
    }
    if (!$worker.WaitForExit(5000) -or $worker.ExitCode) { throw 'Excel integration test failed.' }
    Write-Output 'Confirmed selection A1:E5 and one new chart sheet with four series.'
} finally {
    [IO.File]::WriteAllText((Join-Path $dir 'stop'), '')
    if ($worker -and $worker.WaitForExit(12000)) {
        Write-Output $out.Result
        if ($err.Result) { Write-Warning $err.Result }
        if ($worker.ExitCode -ne 0 -and $owned -and $book -and !$book.Path -and $excel.ActiveWorkbook.Name -eq $bookName -and
            $excel.ActiveSheet.Name -eq $tag -and $sheet.Name -eq $tag) {
            $hasChart = $sheet.ChartObjects().Count -gt 0
            $rangeSelected = !$hasChart -and $excel.Selection.Address() -eq '$A$1:$E$5'
            Write-Output "Independent Excel checks: expected_range=$rangeSelected chart_present=$hasChart"
        }
    }
    if ($owned -and (!$worker -or $worker.HasExited)) {
        if ($book -and !$book.Path -and $book.Name -eq $bookName) { $book.Close($false) }
        if ($excel.Workbooks.Count -eq 0 -and $excel.ProtectedViewWindows.Count -eq 0 -and
            [NexaExcelGuard]::Owner([IntPtr]$excel.Hwnd) -eq $excelPid) { $excel.Quit() }
    }
    foreach ($obj in $sheet,$book,$excel) {
        if ($null -ne $obj) { [void][Runtime.InteropServices.Marshal]::FinalReleaseComObject($obj) }
    }
    if ((!$worker -or $worker.HasExited) -and (Get-Item -LiteralPath $dir).FullName -eq [IO.Path]::GetFullPath($dir)) {
        foreach ($file in (@('stop') + @($steps | ForEach-Object { "$_.ready"; "$_.ok" }))) {
            $item = Join-Path $dir $file
            if (Test-Path -LiteralPath $item -PathType Leaf) { Remove-Item -LiteralPath $item }
        }
        if (!(Get-ChildItem -LiteralPath $dir -Force)) { Remove-Item -LiteralPath $dir }
    }
}
