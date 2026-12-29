# Windows foreground test for the real numbered-camera, click and keyboard
# path. The temporary WPF window must remain in front for the entire run.
# Only synthetic inputs are typed. Screen pixels stay in the test process.
param(
    [Parameter(Mandatory=$true)][string]$TestBinary,
    [ValidateSet('Form','ControlChain','ExtendedChain','Both')][string]$Case='Both',
    [switch]$BuildFixtureOnly,
    [switch]$Caption,
    [switch]$ProbeOnly
)
$ErrorActionPreference='Stop'
$TestBinary = (Resolve-Path -LiteralPath $TestBinary).Path
$test = 'tools::nexa_desktop::sequence::tests::verified_sequence_natives_in_disposable_window'
if (!$BuildFixtureOnly -and !$ProbeOnly -and !(& $TestBinary --list --ignored | Select-String -SimpleMatch $test)) {
    throw 'Pass the nexa-core --lib test binary built with desktop-control.'
}
$framework = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319'
$compiler = Join-Path $framework 'csc.exe'
$name = 'NexaTest' + [guid]::NewGuid().ToString('N')
$dir = Join-Path ([IO.Path]::GetTempPath()) $name
New-Item -ItemType Directory -Path $dir | Out-Null
$exe = Join-Path $dir "$name.exe"
$source = Join-Path $dir 'Fixture.cs'
$prior = @($env:NEXA_CHAIN_FIXTURE,$env:NEXA_CHAIN_PID,$env:NEXA_CHAIN_WINDOW,$env:NEXA_CHAIN_CASE)
try {
@'
using System;
using System.IO;
using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Threading;
using System.Runtime.InteropServices;

class Fixture {
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    static T Named<T>(T control, string name) where T : FrameworkElement {
        AutomationProperties.SetName(control, name);
        AutomationProperties.SetAutomationId(control, "nexaTest" + name);
        return control;
    }
    [STAThread] static void Main(string[] args) {
        SetProcessDpiAwarenessContext(new IntPtr(-4));
        var panel = new StackPanel {Width=460, VerticalAlignment=VerticalAlignment.Center};
        var window = new Window {WindowStartupLocation=WindowStartupLocation.CenterScreen,
            Width=610, Height=460, Background=Brushes.White, FontSize=16,
            Content=panel, Topmost=true, Title=args[0]};
        panel.Children.Add(new TextBlock {Text="Nexa local control test", FontSize=22, Margin=new Thickness(0,0,0,12)});
        var sections = Named(new ListBox {Height=82,SelectionMode=SelectionMode.Single}, "Sections");
        sections.Items.Add(Named(new ListBoxItem {Content="Inbox",Height=36},"Inbox"));
        sections.Items.Add(Named(new ListBoxItem {Content="Drafts",Height=36,
            HorizontalContentAlignment=args[2]=="Caption" ? HorizontalAlignment.Center : HorizontalAlignment.Left},"Drafts"));
        sections.SelectedIndex=0;
        panel.Children.Add(sections);
        var editors=new TextBox[3];
        string[] names={"Title","City","Search"};
        for(int i=0;i<names.Length;i++) {
            panel.Children.Add(new TextBlock {Text=names[i], Margin=new Thickness(0,10,0,3)});
            panel.Children.Add(editors[i]=Named(new TextBox {Height=40,Padding=new Thickness(5)},names[i]));
        }
        var clock = new DispatcherTimer {Interval=TimeSpan.FromMilliseconds(80)};
        int ticks=0;
        window.ContentRendered += (s,e) => {
            window.Activate();
            clock.Start();
        };
        clock.Tick += (s,e) => {
            if (++ticks > 300) { window.Close(); return; }
            var handle=new WindowInteropHelper(window).Handle;
            if (handle!=GetForegroundWindow()) return;
            if (!File.Exists(args[1]+".ready")) File.WriteAllText(args[1]+".ready",handle.ToInt64().ToString());
            bool ok = args[1]=="ControlChain" ?
                (sections.SelectedIndex==1 && editors[0].Text=="" && editors[1].Text=="" && editors[2].Text=="Orchard") :
                (sections.SelectedIndex==0 && editors[0].Text=="Spring" && editors[1].Text=="Kyoto" &&
                 editors[2].Text==(args[1]=="ExtendedChain" ? "Orchard" : ""));
            if (ok) File.WriteAllText(args[1]+".ok","verified");
            else if (File.Exists(args[1]+".ok")) File.Delete(args[1]+".ok");
        };
        new Application().Run(window);
    }
}
'@ | Set-Content -LiteralPath $source -Encoding utf8
    & $compiler /nologo /target:winexe "/out:$exe" "/reference:$framework\WPF\WindowsBase.dll" "/reference:$framework\WPF\PresentationCore.dll" "/reference:$framework\WPF\PresentationFramework.dll" "/reference:$framework\System.Xaml.dll" $source
    if ($LASTEXITCODE -ne 0) { throw 'Could not build the disposable fixture.' }
    if ($BuildFixtureOnly) { return }
    $cases = if ($Case -eq 'Both') { @('Form','ControlChain') } else { @($Case) }
    $alignment = if ($Caption) { 'Caption' } else { 'Row' }
    foreach ($mode in $cases) {
        $fixture = Start-Process -FilePath $exe -ArgumentList @($name,$mode,$alignment) -WorkingDirectory $dir -PassThru -WindowStyle Hidden
        try {
            $ready = Join-Path $dir "$mode.ready"
            for ($attempt=0;$attempt -lt 60 -and !$fixture.HasExited -and !(Test-Path -LiteralPath $ready);$attempt++) {
                Start-Sleep -Milliseconds 100
            }
            $fixture.Refresh()
            if ($fixture.HasExited -or !(Test-Path -LiteralPath $ready) -or
                $fixture.MainWindowHandle.ToInt64() -ne [long](Get-Content -LiteralPath $ready -Raw)) {
                $status = if ($fixture.HasExited) { "exited with code $($fixture.ExitCode)" }
                    elseif ($fixture.MainWindowHandle -eq [IntPtr]::Zero) { 'window was not visible' }
                    elseif (!(Test-Path -LiteralPath $ready)) { 'window did not acquire focus' }
                    else { 'window identity changed' }
                throw "Foreground fixture unavailable ($status). No test input sent."
            }
            $env:NEXA_CHAIN_FIXTURE = $name
            $env:NEXA_CHAIN_PID = $fixture.Id
            $env:NEXA_CHAIN_WINDOW = $fixture.MainWindowHandle.ToInt64()
            $env:NEXA_CHAIN_CASE = $mode
            Start-Sleep -Milliseconds 250
            if ($ProbeOnly) {
                Add-Type -AssemblyName UIAutomationClient
                $window = [System.Windows.Automation.AutomationElement]::FromHandle($fixture.MainWindowHandle)
                if ($window.Current.ProcessId -ne $fixture.Id) { throw 'Wrong test owner' }
                $nodes = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, [System.Windows.Automation.Condition]::TrueCondition)
                foreach ($node in $nodes) {
                    $item = $node.Current
                    if ($item.ProcessId -ne $fixture.Id -or $item.AutomationId -notlike 'nexaTest*') {continue}
                    $rect = $item.BoundingRectangle
                    $point = [System.Windows.Point]::new($rect.Left+$rect.Width/2,$rect.Top+$rect.Height/2)
                    $hit = [System.Windows.Automation.AutomationElement]::FromPoint($point)
                    $same = $hit.Current.ProcessId -eq $fixture.Id -and $hit.Current.AutomationId -eq $item.AutomationId
                    [pscustomobject]@{ FixtureControl=$item.AutomationId; Hit=$same; Patterns=($node.GetSupportedPatterns().ProgrammaticName -join ',') }
                    if (!$same -and $item.AutomationId -eq 'nexaTestDrafts' -and $hit.Current.ProcessId -eq $fixture.Id) {
                        $parent = [System.Windows.Automation.TreeWalker]::RawViewWalker.GetParent($hit)
                        [pscustomobject]@{ CaptionRole=$hit.Current.ControlType.ProgrammaticName
                            SameOwner=$parent.Current.ProcessId -eq $fixture.Id
                            ParentMatches=$parent.Current.AutomationId -eq $item.AutomationId
                            Focusable=$hit.Current.IsKeyboardFocusable
                            HasHandle=$hit.Current.NativeWindowHandle -ne 0
                            Contained=$rect.Contains($hit.Current.BoundingRectangle)
                            Patterns=($hit.GetSupportedPatterns().ProgrammaticName -join ',') }
                    }
                }
                continue
            }
            & $TestBinary --ignored --exact $test --nocapture
            $result = $LASTEXITCODE
            Start-Sleep -Milliseconds 150
            if ($result -ne 0 -or !(Test-Path -LiteralPath (Join-Path $dir "$mode.ok"))) {
                throw "Could not verify $mode. No actions will be replayed."
            }
        } finally {
            if (!$fixture.HasExited) {
                [void]$fixture.CloseMainWindow()
                [void]$fixture.WaitForExit(2000)
            }
        }
    }
} finally {
    $env:NEXA_CHAIN_FIXTURE,$env:NEXA_CHAIN_PID,$env:NEXA_CHAIN_WINDOW,$env:NEXA_CHAIN_CASE = $prior
    if ((!$fixture -or $fixture.HasExited) -and (Get-Item -LiteralPath $dir).FullName -eq [IO.Path]::GetFullPath($dir)) {
        foreach ($file in @('Fixture.cs',"$name.exe",'Form.ready','Form.ok','ControlChain.ready','ControlChain.ok','ExtendedChain.ready','ExtendedChain.ok')) {
            $path=Join-Path $dir $file
            if (Test-Path -LiteralPath $path -PathType Leaf) { Remove-Item -LiteralPath $path }
        }
        if (!(Get-ChildItem -LiteralPath $dir -Force)) { Remove-Item -LiteralPath $dir }
    }
}
