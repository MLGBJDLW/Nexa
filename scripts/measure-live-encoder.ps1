# The default only probes capabilities. -EncodeFrames 24 also builds a
# synthetic NV12 test using MinGW-w64 and the hardware-only MFT list.
# Neither mode uses capture, microphone, a provider or network.
[CmdletBinding()]
param([ValidateRange(0, 120)][int]$EncodeFrames = 0)
$ErrorActionPreference = 'Stop'
if ([Environment]::OSVersion.Platform -ne [PlatformID]::Win32NT) {
    throw 'This probe requires Windows Media Foundation.'
}
if (-not ('Nexa.LiveEncoderProbe' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
namespace Nexa {
    public static class LiveEncoderProbe {
        [StructLayout(LayoutKind.Sequential)]
        struct MediaType { public Guid major, subtype; }
        [DllImport("mfplat.dll")] static extern int MFStartup(uint version, uint flags);
        [DllImport("mfplat.dll")] static extern int MFShutdown();
        [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
        [DllImport("user32.dll")] static extern int GetDisplayConfigBufferSizes(uint flags, out uint paths, out uint modes);

        public static int DesktopMonitorCount() { return GetSystemMetrics(80); } // SM_CMONITORS
        public static int? ActiveDisplayPaths() {
            uint paths, modes;
            return GetDisplayConfigBufferSizes(2, out paths, out modes) == 0 ? (int?)paths : null;
        }
        [DllImport("mfplat.dll")] static extern int MFTEnumEx(Guid category, uint flags,
            ref MediaType input, ref MediaType output, out IntPtr entries, out uint count);
        [DllImport("d3d11.dll")] static extern int D3D11CreateDevice(IntPtr adapter, uint driver, IntPtr software,
            uint flags, IntPtr levels, uint count, uint version, out IntPtr device, out uint level, out IntPtr context);

        [UnmanagedFunctionPointer(CallingConvention.StdCall)]
        delegate int Activate(IntPtr self, ref Guid iid, out IntPtr transform);
        [UnmanagedFunctionPointer(CallingConvention.StdCall)]
        delegate int Shutdown(IntPtr self);
        [UnmanagedFunctionPointer(CallingConvention.StdCall)]
        delegate int Attributes(IntPtr self, out IntPtr attributes);
        [UnmanagedFunctionPointer(CallingConvention.StdCall)]
        delegate int Uint32(IntPtr self, ref Guid key, out uint value);
        static T Method<T>(IntPtr self, int slot) where T:class {
            IntPtr fn = Marshal.ReadIntPtr(Marshal.ReadIntPtr(self), slot * IntPtr.Size);
            return (T)(object)Marshal.GetDelegateForFunctionPointer(fn, typeof(T));
        }
        static void Release(IntPtr p) { if (p != IntPtr.Zero) Marshal.Release(p); }

        public static int[] Run() {
            int[] counts = new int[4];
            IntPtr device, context;
            uint level;
            // D3D_DRIVER_TYPE_HARDWARE, D3D11_CREATE_DEVICE_VIDEO_SUPPORT, SDK 7.
            int hr = D3D11CreateDevice(IntPtr.Zero, 1, IntPtr.Zero, 0x800,
                IntPtr.Zero, 0, 7, out device, out level, out context);
            counts[0] = hr >= 0 && device != IntPtr.Zero ? 1 : 0;
            Release(context); Release(device);
            Marshal.ThrowExceptionForHR(MFStartup(0x20070, 0));
            IntPtr entries = IntPtr.Zero;
            uint count = 0;
            try {
                Guid category = new Guid("f79eac7d-e545-4387-bdee-d647d7bde42a");
                Guid video = new Guid("73646976-0000-0010-8000-00aa00389b71");
                MediaType input = new MediaType { major = video, subtype = new Guid("3231564e-0000-0010-8000-00aa00389b71") };
                MediaType output = new MediaType { major = video, subtype = new Guid("34363248-0000-0010-8000-00aa00389b71") };
                Guid iid = new Guid("bf94c121-5b05-4e6f-8000-ba598961414d");
                Guid aware = new Guid("206b4fc8-fcf9-4c51-afe3-9764369e33a0");
                // Hardware only, sorted and filtered by the platform.
                Marshal.ThrowExceptionForHR(MFTEnumEx(category, 4 | 64, ref input, ref output, out entries, out count));
                counts[1] = checked((int)count);
                for (int i = 0; i < counts[1]; i++) {
                    IntPtr item = Marshal.ReadIntPtr(entries, i * IntPtr.Size);
                    IntPtr transform, attrs = IntPtr.Zero;
                    // IMFActivate extends IMFAttributes (IUnknown + 30 methods).
                    if (Method<Activate>(item, 33)(item, ref iid, out transform) < 0) continue;
                    try {
                        counts[2]++;
                        uint value;
                        // IMFTransform::GetAttributes and IMFAttributes::GetUINT32.
                        if (Method<Attributes>(transform, 8)(transform, out attrs) >= 0 &&
                            Method<Uint32>(attrs, 7)(attrs, ref aware, out value) >= 0 && value != 0) counts[3]++;
                    } finally {
                        Release(attrs);
                        Method<Shutdown>(item, 34)(item);
                        Release(transform);
                    }
                }
            } finally {
                if (entries != IntPtr.Zero) {
                    for (int i = 0; i < count; i++) Release(Marshal.ReadIntPtr(entries, i * IntPtr.Size));
                    Marshal.FreeCoTaskMem(entries);
                }
                MFShutdown();
            }
            return counts;
        }
    }
}
'@
}
$counts = [Nexa.LiveEncoderProbe]::Run()
$attempts = @()
$encoded = 0
if ($EncodeFrames -gt 0) {
    $compiler = (Get-Command -CommandType Application 'g++.exe' -ErrorAction Stop).Source
    $binary = Join-Path ([IO.Path]::GetTempPath()) ("nexa-encoder-" + [guid]::NewGuid().ToString('N') + ".exe")
    try {
        & $compiler '-D_WIN32_WINNT=0x0A00' '-std=c++17' '-O2' '-Wall' '-Wextra' '-static' `
            (Join-Path $PSScriptRoot 'measure-live-encoder.cpp') '-o' $binary `
            '-lmfplat' '-lmfuuid' '-lole32' '-luuid'
        if ($LASTEXITCODE -ne 0) { throw 'Cannot build the Media Foundation diagnostic.' }
        $output = & $binary $EncodeFrames
        if ($LASTEXITCODE -ne 0) { throw 'The Media Foundation diagnostic failed to initialize.' }
        $attempts = @(($output | ConvertFrom-Json) | Where-Object { $null -ne $_ })
        $success = $attempts | Where-Object { $_.errorLine -eq 0 } | Select-Object -First 1
        if ($success) { $encoded = $success.encodedFrames }
    } finally {
        if (Test-Path -LiteralPath $binary) { Remove-Item -LiteralPath $binary -Force }
    }
}
[ordered]@{
    desktopMonitors = [Nexa.LiveEncoderProbe]::DesktopMonitorCount()
    activeDisplayPaths = [Nexa.LiveEncoderProbe]::ActiveDisplayPaths()
    d3d11VideoDevice = [bool]$counts[0]
    nv12H264HardwareTransforms = $counts[1]
    activated = $counts[2]
    d3d11Aware = $counts[3]
    syntheticFramesRequested = $EncodeFrames
    encodedFrames = $encoded
    attempts = $attempts
    videoTrackNegotiated = $false
} | ConvertTo-Json -Depth 4 -Compress
