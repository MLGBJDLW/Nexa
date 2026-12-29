# Windows local recognizer check. The default feeds synthetic SAPI audio
# directly into memory. Audio is never played, stored or sent to a provider.
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$WorkerDirectory,
    [ValidateSet(16000,24000)][int]$SampleRate = 16000,
    [switch]$Microphone
)
$ErrorActionPreference = 'Stop'
$worker = (Resolve-Path -LiteralPath (Join-Path $WorkerDirectory 'nexa-voice.exe')).Path
if (-not ('Nexa.VoiceTrial' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
namespace Nexa {
    public static class VoiceTrial {
        [StructLayout(LayoutKind.Sequential, Pack=2)]
        struct Format {
            public ushort type, channels;
            public uint rate, bytes;
            public ushort align, bits, extra;
        }
        [StructLayout(LayoutKind.Sequential)]
        struct Header {
            public IntPtr data;
            public uint length, recorded;
            public UIntPtr user;
            public uint flags, loops;
            public IntPtr next;
            public UIntPtr reserved;
        }
        [DllImport("winmm.dll")] public static extern uint waveInGetNumDevs();
        [DllImport("winmm.dll")] static extern uint waveInOpen(out IntPtr handle, uint id, ref Format fmt,
            IntPtr callback, IntPtr instance, uint flags);
        [DllImport("winmm.dll")] static extern uint waveInPrepareHeader(IntPtr h, IntPtr p, uint len);
        [DllImport("winmm.dll")] static extern uint waveInAddBuffer(IntPtr h, IntPtr p, uint len);
        [DllImport("winmm.dll")] static extern uint waveInStart(IntPtr h);
        [DllImport("winmm.dll")] static extern uint waveInReset(IntPtr h);
        [DllImport("winmm.dll")] static extern uint waveInUnprepareHeader(IntPtr h, IntPtr p, uint len);
        [DllImport("winmm.dll")] static extern uint waveInClose(IntPtr h);
        static void Check(uint code) {
            if (code != 0) throw new IOException("Microphone capture failed, WinMM code " + code);
        }
        public static void Capture(BinaryWriter writer, int epoch, int rate) {
            var fmt = new Format { type=1, channels=1, rate=(uint)rate, bytes=(uint)rate*2, align=2, bits=16 };
            IntPtr h;
            int size = rate * 2 / 25;
            uint len = (uint)Marshal.SizeOf(typeof(Header));
            var pcm = new byte[size];
            const int count = 100; // four seconds of 40 ms packets
            IntPtr[] headers = new IntPtr[count], data = new IntPtr[count];
            Check(waveInOpen(out h, 0xffffffff, ref fmt, IntPtr.Zero, IntPtr.Zero, 0));
            int prepared = 0;
            try {
                for (int i=0; i<count; i++) {
                    data[i] = Marshal.AllocHGlobal(size);
                    headers[i] = Marshal.AllocHGlobal((int)len);
                    Marshal.StructureToPtr(new Header{data=data[i],length=(uint)size},headers[i],false);
                    Check(waveInPrepareHeader(h,headers[i],len));
                    prepared++;
                    Check(waveInAddBuffer(h,headers[i],len));
                }
                var elapsed = Stopwatch.StartNew();
                Check(waveInStart(h));
                for (int i=0; i<count; i++) {
                    while (true) {
                        if (elapsed.ElapsedMilliseconds > 5500) throw new TimeoutException("Microphone stalled.");
                        var b = (Header)Marshal.PtrToStructure(headers[i],typeof(Header));
                        if ((b.flags & 1) != 0) {
                            if (b.recorded != size) throw new IOException("Incomplete microphone input.");
                            Marshal.Copy(data[i],pcm,0,size);
                            writer.Write(epoch);
                            writer.Write(size/2);
                            writer.Write(pcm);
                            writer.Flush();
                            break;
                        }
                        Thread.Sleep(2);
                    }
                }
            } finally {
                waveInReset(h);
                for (int i=0; i<count; i++) {
                    if (i < prepared && waveInUnprepareHeader(h,headers[i],len) != 0) continue;
                    if (headers[i] != IntPtr.Zero) Marshal.FreeHGlobal(headers[i]);
                    if (data[i] != IntPtr.Zero) Marshal.FreeHGlobal(data[i]);
                }
                waveInClose(h);
            }
        }
    }
}
'@
}
function Read-VoiceTrialLine([System.Diagnostics.Process]$Process) {
    $next = $Process.StandardOutput.ReadLineAsync()
    if (-not $next.Wait(10000) -or $null -eq $next.Result) { throw 'The local recognizer did not respond.' }
    $next.Result
}
$cases = @('一加一等于几', '现在几点了', '今天星期几', '能听到我说话吗', '停止')
$devices = [Nexa.VoiceTrial]::waveInGetNumDevs()
if ($Microphone) {
    if ($devices -eq 0) { throw 'No microphone input device available.' }
    if ([Console]::IsInputRedirected) { throw 'Use an interactive terminal for the microphone trial.' }
    $cases = @($cases[0])
} else {
    $voice = New-Object -ComObject SAPI.SpVoice
    $voice.Voice = $voice.GetVoices('Language=804').Item(0)
}
$proc = New-Object System.Diagnostics.Process
$proc.StartInfo.FileName = $worker
$proc.StartInfo.WorkingDirectory = Split-Path $worker
$proc.StartInfo.Arguments = "$SampleRate"
$proc.StartInfo.UseShellExecute = $false
$proc.StartInfo.CreateNoWindow = $true
$proc.StartInfo.WindowStyle = [Diagnostics.ProcessWindowStyle]::Hidden
$proc.StartInfo.RedirectStandardInput = $true
$proc.StartInfo.RedirectStandardOutput = $true
$proc.StartInfo.RedirectStandardError = $true
$proc.StartInfo.StandardOutputEncoding = [Text.Encoding]::UTF8
$clock = [Diagnostics.Stopwatch]::StartNew()
$started = $false
$tab = [char]9
try {
    $started = $proc.Start()
    if (-not $started) { throw 'Cannot start the local recognizer.' }
    $proc.BeginErrorReadLine()
    if ((Read-VoiceTrialLine $proc) -ne ("ready" + $tab + "final-v1")) { throw 'Rebuild the local recognizer for final-v1.' }
    $setupMs = $clock.ElapsedMilliseconds
    $writer = [IO.BinaryWriter]::new($proc.StandardInput.BaseStream)
    $samples = for ($i=0; $i -lt $cases.Count; $i++) {
        $epoch = $i + 1
        if ($Microphone) {
            Write-Host "本次使用默认麦克风录制 4 秒，仅送给本机识别器，不保存音频和转写。请说「$($cases[0])」。"
            if ((Read-Host '输入 START 并按回车开始，其他输入取消') -cne 'START') { throw 'Cancelled before recording.' }
            $clock.Restart()
            [Nexa.VoiceTrial]::Capture($writer, $epoch, $SampleRate)
            $audioMs = 4000
        } else {
            $memory = New-Object -ComObject SAPI.SpMemoryStream
            $format = New-Object -ComObject SAPI.SpAudioFormat
            $format.Type = if ($SampleRate -eq 16000) {18} else {26}
            if ($format.GetWaveFormatEx().SamplesPerSec -ne $SampleRate) { throw 'Unsupported SAPI sample rate.' }
            $memory.Format = $format
            $voice.AudioOutputStream = $memory
            $null = $voice.Speak($cases[$i],0)
            [byte[]]$pcm = $memory.GetData()
            $audioMs = [Math]::Round($pcm.Length * 500 / $SampleRate)
            $clock.Restart()
            for ($offset=0; $offset -lt $pcm.Length; $offset+=$n) {
                $n = [Math]::Min([int]($SampleRate * 2 / 25), $pcm.Length-$offset)
                $writer.Write([int]$epoch)
                $writer.Write([int]($n/2))
                $writer.Write($pcm,$offset,$n)
            }
        }
        $writer.Write([int]$epoch)
        $writer.Write([int]0)
        $writer.Flush()
        $sealed = $clock.ElapsedMilliseconds
        $prefix = "$epoch" + $tab + 'final' + $tab
        do {
            $line = Read-VoiceTrialLine $proc
            if (-not $line.StartsWith("$epoch" + $tab)) { throw 'Unexpected recognizer epoch.' }
        } until ($line.StartsWith($prefix))
        $elapsed = $clock.ElapsedMilliseconds
        [ordered]@{sample=$epoch; audioMs=$audioMs; elapsedMs=$elapsed; sealToFinalMs=$elapsed-$sealed;
            matched=($line -ceq ($prefix + $cases[$i]))}
    }
    [ordered]@{
        source=if ($Microphone) {'default-input'} else {'synthetic-unpaced'}
        inputDeviceCount=$devices
        rate=$SampleRate
        setupMs=$setupMs
        samples=@($samples)
    } | ConvertTo-Json -Depth 4 -Compress
} finally {
    if ($started -and -not $proc.HasExited) { $proc.Kill(); $null = $proc.WaitForExit(2000) }
    $proc.Dispose()
}
