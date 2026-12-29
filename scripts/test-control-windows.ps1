# Run with pwsh -NoProfile -File scripts/test-control-windows.ps1 [-Full].
# Process-local environment only. No installers, profile changes or admin rights.
[CmdletBinding()]
param(
    [switch]$Full,
    [switch]$EnvironmentOnly,
    [string]$Toolset,
    [string]$Sdk,
    [string]$Perl,
    [ValidateRange(1,32)][int]$Jobs = 8
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Use PowerShell 7 on Windows x64.' }
$env:PERL_BADLANG = '0'
$repo = Split-Path -Parent $PSScriptRoot
$cache = Join-Path $repo 'target'
$pf86 = [Environment]::GetFolderPath([Environment+SpecialFolder]::ProgramFilesX86)
if (!$Toolset -and !$env:VCToolsInstallDir) {
    $vswhere = Join-Path $pf86 'Microsoft Visual Studio/Installer/vswhere.exe'
    if (Test-Path -LiteralPath $vswhere) {
        $install = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath
        if ($install) {
            & (Join-Path $install 'Common7/Tools/Launch-VsDevShell.ps1') -Arch amd64 -HostArch amd64 -SkipAutomaticLocation
        }
    }
    if (!$env:VCToolsInstallDir) {
        $Toolset = Get-ChildItem -Path "$cache/vctools/Contents/VC/Tools/MSVC/*" -Directory -ErrorAction SilentlyContinue |
            Sort-Object { [version]$_.Name } -Descending | Select-Object -First 1 -ExpandProperty FullName
    }
}
if ($Toolset) {
    $vc = (Resolve-Path -LiteralPath $Toolset).Path
    if (!$Sdk) { $Sdk = Join-Path $env:LOCALAPPDATA 'cargo-xwin/xwin/sdk' }
    $sdkRoot = (Resolve-Path -LiteralPath $Sdk).Path
    $sdkBin = Get-ChildItem -Path "$pf86/Windows Kits/10/bin/*/x64" -Directory |
        Where-Object { Test-Path -LiteralPath "$($_.FullName)/rc.exe" } |
        Sort-Object { [version]$_.Parent.Name } -Descending | Select-Object -First 1 -ExpandProperty FullName
    foreach ($file in @("$vc/bin/Hostx64/x64/link.exe", "$vc/lib/x64/libcmt.lib",
        "$sdkRoot/lib/um/x86_64/kernel32.lib","$sdkRoot/lib/ucrt/x86_64/ucrt.lib","$sdkRoot/include/um/windows.h")) {
        if (!(Test-Path -LiteralPath $file)) { throw "Incomplete MSVC or xwin SDK. Missing $file" }
    }
    $env:PATH = "$vc\bin\Hostx64\x64;$sdkBin;$env:PATH"
    $env:VCToolsInstallDir = "$vc\"
    $env:VCINSTALLDIR = (Get-Item -LiteralPath $vc).Parent.Parent.Parent.FullName + '\'
    $env:INCLUDE = "$vc\include;$sdkRoot\include\ucrt;$sdkRoot\include\um;$sdkRoot\include\shared;$sdkRoot\include\winrt"
    $env:LIB = "$vc\lib\x64;$sdkRoot\lib\um\x86_64;$sdkRoot\lib\ucrt\x86_64"
}
foreach ($binary in 'cl.exe','link.exe','nmake.exe','rc.exe') {
    $command = Get-Command -Name $binary -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if (!$command) { throw "Missing $binary. Install the Visual Studio C++ x64 workload and Windows SDK, or specify -Toolset and -Sdk." }
    if ($binary -eq 'link.exe' -and !(Test-Path -LiteralPath (Join-Path (Split-Path $command.Source) 'cl.exe'))) {
        throw 'The first link.exe is not the MSVC linker. Use the x64 developer shell.'
    }
    Write-Host "$binary $($command.Source)"
}
if (!$Perl) {
    $Perl = @($env:OPENSSL_SRC_PERL,"$cache/dev-perl/perl/bin/perl.exe","C:/Strawberry/perl/bin/perl.exe") +
        @(Get-Command -Name perl.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -ExpandProperty Source) |
        Where-Object { $_ -and (Test-Path -LiteralPath $_ -PathType Leaf) -and
            ((& $_ -MConfig -MLocale::Maketext::Simple -MExtUtils::MakeMaker -e 'print $^O' 2>$null) -eq 'MSWin32') } |
        Select-Object -First 1
}
if (!$Perl -or (& $Perl -MConfig -MLocale::Maketext::Simple -MExtUtils::MakeMaker -e 'print $^O') -ne 'MSWin32') {
    throw 'Provide native x64 Strawberry Perl using -Perl. Do not combine Git Perl with another Perl installation.'
}
$env:OPENSSL_SRC_PERL = (Resolve-Path -LiteralPath $Perl).Path
$env:PATH = "$(Split-Path $env:OPENSSL_SRC_PERL);$env:PATH"
if ((rustc -vV) -notcontains 'host: x86_64-pc-windows-msvc' -or
    ($env:CARGO_BUILD_TARGET -and $env:CARGO_BUILD_TARGET -ne 'x86_64-pc-windows-msvc')) {
    throw 'Select the stable x86_64-pc-windows-msvc toolchain and clear CARGO_BUILD_TARGET. The default OCR build requires MSVC.'
}
Write-Host "Native Perl $env:OPENSSL_SRC_PERL"
if ($EnvironmentOnly) { return }
Push-Location $repo
try {
    $logDir = Join-Path $cache 'control-validation'
    New-Item -ItemType Directory -Force -Path $logDir | Out-Null
    if (!(Test-Path -LiteralPath 'apps/desktop/dist/index.html')) {
        npm run build --prefix apps/desktop
        if ($LASTEXITCODE) { throw 'Desktop frontend build failed.' }
    }
    $filters = @('control_workflow','control_task','verified_sequence','scratchpad_pages','hybrid_task_notes',
        'desktop_annotation','drawing_raster','private_database::','allow_all','phone_control','paired_retry',
        'fast_voice_refines','paired_video_requires','local_answer_seals','omni_stages','custom_team')
    # Reuse the Windows terminal/browser test build. The desktop still
    # enables host-tools, including native input. Full runs retain the
    # optional embedding, OCR and video features.
    $arguments = @('test','--locked')
    if (!$Full) { $arguments += '--no-default-features' }
    $arguments += @('-p','nexa-core','-p','nexa-desktop','-p','nexa-remote',
        '--features','nexa-core/desktop-control','--lib','--bin','nexa-desktop','--test','remote_protocol','-j',$Jobs,
        '--','--test-threads=6')
    if (!$Full) { $arguments += $filters }
    $name = if ($Full) { 'full' } else { 'focused' }
    $log = Join-Path $logDir "$name.log"
    Write-Host "Cargo output: $log"
    & cargo @arguments *> $log
    if ($LASTEXITCODE) {
        Get-Content -LiteralPath $log -Tail 35
        throw "Regression failed. See $log"
    }
    foreach ($required in 'control_workflow','control_task','desktop_annotation','private_database','paired_video_requires') {
        if (!(Select-String -LiteralPath $log -Pattern "test .*$required.* \.\.\. ok" -Quiet)) {
            throw "No passing test for $required"
        }
    }
    Select-String -LiteralPath $log -Pattern '^test result:' | ForEach-Object { Write-Host $_.Line }
} finally {
    Pop-Location
}
