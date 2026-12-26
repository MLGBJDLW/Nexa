# Windows-only, opt-in Qwen Omni test. Only generated speech and images are sent.
# Set NEXA_QWEN_LIVE_TEST_KEY before a live run. The service may charge for usage.
# -GenerateOnly keeps the generated media under target without connecting.
[CmdletBinding()]
param([string]$TestBinary, [switch]$GenerateOnly)

$ErrorActionPreference = 'Stop'
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) { throw 'This trial requires Windows.' }
$root = Split-Path -Parent $PSScriptRoot
if (!$GenerateOnly) {
    if ([string]::IsNullOrWhiteSpace($env:NEXA_QWEN_LIVE_TEST_KEY)) {
        throw 'Set NEXA_QWEN_LIVE_TEST_KEY for a live trial, or use -GenerateOnly without credentials.'
    }
    if (!$TestBinary) {
        # Build scripts have no need for the test credential.
        $key = $env:NEXA_QWEN_LIVE_TEST_KEY
        try {
            $env:NEXA_QWEN_LIVE_TEST_KEY = $null
            $artifacts = & cargo build --locked --manifest-path (Join-Path $root 'Cargo.toml') -p nexa-core --no-default-features --features host-tools,developer-eval --example nexa_omni_trials --message-format=json
            if ($LASTEXITCODE -ne 0) { throw 'Could not build nexa_omni_trials.' }
            $TestBinary = $artifacts | ForEach-Object { $_ | ConvertFrom-Json } |
                Where-Object { $_.target.name -eq 'nexa_omni_trials' -and $_.executable } |
                Select-Object -Last 1 -ExpandProperty executable
        } finally {
            $env:NEXA_QWEN_LIVE_TEST_KEY = $key
        }
    }
    $TestBinary = (Resolve-Path -LiteralPath $TestBinary).Path
}

Add-Type -AssemblyName System.Speech
Add-Type -AssemblyName System.Drawing
$token = [guid]::NewGuid().ToString('N')
$folder = Join-Path $root "target/nexa-omni-$token"
New-Item -ItemType Directory -Path $folder | Out-Null
$lines = @(
    '打开浏览器'
    '关掉当前这个标签页'
    '恢复刚才关闭的标签页'
    '切换到下一个标签页'
    '回到上一个标签页'
    '新建一个标签页'
    '关掉刚才新建的那个标签页'
    '不要关闭任何标签页，告诉我第二个标签页叫什么'
    '先新建一个标签页，再切回上一个标签页'
)

try {
    $voice = [System.Speech.Synthesis.SpeechSynthesizer]::new()
    try {
        $installed = $voice.GetInstalledVoices([cultureinfo]'zh-CN') | Where-Object { $_.Enabled }
        if (!$installed) { throw 'Install a Mandarin Chinese desktop speech voice to generate the test audio.' }
        $huihui = $installed | Where-Object { $_.VoiceInfo.Name -eq 'Microsoft Huihui Desktop' }
        $selected = if ($huihui) { $huihui } else { $installed }
        $voice.SelectVoice(@($selected)[0].VoiceInfo.Name)
        $format = [System.Speech.AudioFormat.SpeechAudioFormatInfo]::new(16000,
            [System.Speech.AudioFormat.AudioBitsPerSample]::Sixteen, [System.Speech.AudioFormat.AudioChannel]::Mono)
        for ($i = 0; $i -lt $lines.Count; $i++) {
            $stream = [IO.MemoryStream]::new()
            try {
                $voice.SetOutputToAudioStream($stream, $format)
                $voice.Speak($lines[$i])
                $voice.SetOutputToNull()
                [IO.File]::WriteAllBytes((Join-Path $folder "$($i + 1).pcm"), $stream.ToArray())
            } finally { $stream.Dispose() }
        }
    } finally { $voice.Dispose() }

    $label = [Drawing.Font]::new('Consolas', 20)
    $title = [Drawing.Font]::new('Segoe UI', 30)
    $tab = [Drawing.Font]::new('Segoe UI', 14)
    $add = [Drawing.Font]::new('Segoe UI', 18)
    $taskbar = [Drawing.Font]::new('Segoe UI', 12)
    $white = [Drawing.Brushes]::White
    $black = [Drawing.Brushes]::Black
    try {
        foreach ($n in 200..209) {
            $canvas = [Drawing.Bitmap]::new(1080,680)
            $g = [Drawing.Graphics]::FromImage($canvas)
            try {
                $g.Clear([Drawing.Color]::White)
                $g.FillRectangle($black,0,0,1080,38)
                $g.DrawString("FRAME $n   FULL",$label,$white,8,2)
                if ($n -eq 200) {
                    $g.FillRectangle([Drawing.Brushes]::SteelBlue,0,38,1080,614)
                    $g.DrawString('Windows desktop',$title,$white,400,285)
                } else {
                    $g.FillRectangle([Drawing.Brushes]::LightGray,0,38,1080,42)
                    $tabs = @('Calendar','Tasks','Notes')
                    $active = 2
                    if ($n -eq 202) { $tabs = @('Calendar','Tasks'); $active = 1 }
                    if ($n -eq 204) { $active = 0 }
                    if ($n -in 206,208,209) { $tabs += 'New Tab'; $active = 3 }
                    if ($n -eq 209) { $active = 2 }
                    for ($j = 0; $j -lt $tabs.Count; $j++) {
                        $x = 12 + 210 * $j
                        if ($j -eq $active) { $g.FillRectangle($white,$x,43,208,37) }
                        $g.DrawString($tabs[$j],$tab,$black,($x+6),48)
                        $g.DrawString('×',$tab,$black,($x+174),48)
                    }
                    $g.DrawString('+',$add,$black,(23+210*$tabs.Count),43)
                    $g.DrawString('—     □     ×',$tab,$black,950,48)
                    $g.DrawString('←    →    ↻      https://example.test/'+$tabs[$active],$tab,$black,12,89)
                    $g.DrawLine([Drawing.Pens]::LightGray,0,126,1080,126)
                    $g.DrawString($tabs[$active],$title,$black,450,250)
                }
                $g.FillRectangle($black,0,652,1080,28)
                $g.DrawString('Windows                     Edge                    File Explorer                     Settings',$taskbar,$white,170,654)
                $canvas.Save((Join-Path $folder "$n.jpg"),[Drawing.Imaging.ImageFormat]::Jpeg)
            } finally { $g.Dispose(); $canvas.Dispose() }
        }
    } finally { foreach ($font in $label,$title,$tab,$add,$taskbar) { $font.Dispose() } }

    if ($GenerateOnly) {
        Write-Output $token
    } else {
        & $TestBinary $token
        if ($LASTEXITCODE -ne 0) { throw 'The Qwen Omni regression trial failed.' }
    }
} finally {
    if (!$GenerateOnly) {
        foreach ($name in @((1..9 | ForEach-Object { "$_.pcm" })) + @(200..209 | ForEach-Object { "$_.jpg" })) {
            $file = Join-Path $folder $name
            if (Test-Path -LiteralPath $file -PathType Leaf) { Remove-Item -LiteralPath $file }
        }
        if (!(Get-ChildItem -LiteralPath $folder -Force)) { Remove-Item -LiteralPath $folder }
    }
}
