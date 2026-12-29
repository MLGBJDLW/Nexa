# Build the Android library only, without installing an app or creating
# symlinks in the Gradle project. Run from a Windows x64 VS developer shell.
[CmdletBinding()]
param(
    [string]$Ndk = $env:NDK_HOME,
    [string]$GitTools = "$env:ProgramFiles\Git\usr\bin",
    [string]$PerlLibrary,
    [string]$TargetDir,
    [switch]$Offline,
    [ValidateRange(1,32)][int]$Jobs = 8
)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
if (-not $env:ANDROID_HOME) { $env:ANDROID_HOME = "$env:LOCALAPPDATA\Android\Sdk" }
if (-not $Ndk) { $Ndk = "$env:ANDROID_HOME\ndk\27.2.12479018" }
if (-not $TargetDir) { $TargetDir = Join-Path $root 'apps/mobile/src-tauri/target' }
$env:NDK_HOME = (Resolve-Path -LiteralPath $Ndk).Path
$env:ANDROID_NDK_HOME = $env:NDK_HOME
$env:ANDROID_NDK_ROOT = $env:NDK_HOME
$env:ANDROID_SDK_ROOT = $env:ANDROID_HOME
$env:CARGO_TARGET_DIR = [IO.Path]::GetFullPath($TargetDir)
$llvm = Join-Path $env:NDK_HOME 'toolchains/llvm/prebuilt/windows-x86_64/bin'
$make = Join-Path $env:NDK_HOME 'prebuilt/windows-x86_64/bin'
$linker = Get-Command -CommandType Application link.exe -ErrorAction Stop | Select-Object -First 1
if (!(Test-Path -LiteralPath (Join-Path (Split-Path $linker.Source) 'cl.exe'))) {
    throw 'Run from the x64 MSVC developer shell. A Unix link.exe cannot link Windows build scripts.'
}
$env:PATH = "$(Split-Path $linker.Source);$llvm;$make;$GitTools;$env:PATH"
$env:OPENSSL_SRC_PERL = (Resolve-Path -LiteralPath "$GitTools/perl.exe").Path
# OpenSSL targets Linux for Android. Its build requires Unix Perl and a
# POSIX shell. Minimal Git distributions omit a few pure Perl modules.
if ($PerlLibrary) {
    $modules = Join-Path $env:CARGO_TARGET_DIR 'android-perl'
    New-Item -ItemType Directory -Path "$modules/Locale/Maketext" -Force | Out-Null
    foreach ($name in 'Locale/Maketext.pm','Locale/Maketext/Simple.pm','ExtUtils','Pod') {
        $from = Join-Path $PerlLibrary $name
        $to = Split-Path (Join-Path $modules $name)
        Copy-Item -LiteralPath $from -Destination $to -Recurse -Force
    }
    $env:PERL5LIB = & "$GitTools/cygpath.exe" -u $modules
    $env:MSYS2_ENV_CONV_EXCL = 'PERL5LIB'
}
& $env:OPENSSL_SRC_PERL -MLocale::Maketext::Simple -MExtUtils::MakeMaker -MPod::Usage -e 'exit 0'
if ($LASTEXITCODE -ne 0) { throw 'Provide -PerlLibrary with the lib directory from a full Perl installation.' }

# Use tool basenames. Windows backslashes in a generated Unix Makefile
# would turn a valid compiler path into an unresolvable command.
$env:CC_aarch64_linux_android = 'clang.exe'
$env:CXX_aarch64_linux_android = 'clang++.exe'
$env:CFLAGS_aarch64_linux_android = '--target=aarch64-linux-android28'
$env:CXXFLAGS_aarch64_linux_android = '--target=aarch64-linux-android28'
$env:AR_aarch64_linux_android = 'llvm-ar.exe'
$env:RANLIB_aarch64_linux_android = 'llvm-ranlib.exe'
$env:CARGO_TARGET_AARCH64_LINUX_ANDROID_LINKER = (Resolve-Path -LiteralPath "$llvm/aarch64-linux-android28-clang.cmd").Path
$env:MAKEFLAGS = "-j$Jobs"
$env:CARGO_PROFILE_DEV_DEBUG = '0'
$env:TAURI_ANDROID_PACKAGE_UNESCAPED = 'com.nexa.mobile'
$env:TAURI_ANDROID_PACKAGE_NAME = 'com.nexa.mobile'
$env:TAURI_ANDROID_PACKAGE_NAME_PREFIX = 'com_nexa'
$env:TAURI_ANDROID_PACKAGE_NAME_APP_NAME = 'mobile'
$options = @('build','--manifest-path',"$root/apps/mobile/src-tauri/Cargo.toml",'--locked',
    '--target','aarch64-linux-android','--lib','--features','tauri/custom-protocol','-j',$Jobs)
if ($Offline) { $options += '--offline' }
& cargo @options
if ($LASTEXITCODE -ne 0) { throw 'Android ARM64 library build failed.' }
$library = Join-Path $env:CARGO_TARGET_DIR 'aarch64-linux-android/debug/libnexa_mobile_lib.so'
& "$llvm/llvm-readelf.exe" --file-header $library | Select-String 'Machine:'
if ($LASTEXITCODE -ne 0) { throw 'Cannot inspect ARM64 library.' }
Write-Output $library
