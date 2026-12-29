# Interactive Windows checkout test. The temporary editor records input
# receipts locally. It has no network, messaging or browser dependency.
param([string]$TestBinary, [switch]$CrossAppOnly, [switch]$WaitForStart, [switch]$ObserveOnly, [switch]$Continuous, [switch]$ControllerFollow, [switch]$StartOnly, [switch]$HostStartOnly,
    [ValidateSet('Normal','Layered','MaskedBackdrop')][string]$Surface='Normal',
    [ValidateSet('Start','Taskbar','Notifications','Background')][string]$ShellOnly)
$ErrorActionPreference = 'Stop'
if ($ShellOnly) {
    if ($WaitForStart -or $StartOnly) { throw 'Run the shell check on its own.' }
    $StartOnly = $true
}
if ($HostStartOnly -and ($StartOnly -or $Continuous -or $ControllerFollow -or $ObserveOnly -or $CrossAppOnly -or $WaitForStart)) {
    throw 'Run the two host foreground checks on their own.'
}
if ($ControllerFollow) { $Continuous = $true }
if ($StartOnly -and ($Continuous -or $ObserveOnly -or $CrossAppOnly)) {throw 'Select only one interactive test.'}
if ($ObserveOnly -and $CrossAppOnly) { throw 'Select one desktop test.' }
if ($Continuous -and ($CrossAppOnly -or $ObserveOnly -or $WaitForStart)) { throw 'Continuous requires only the core lib test binary.' }
if (!$ObserveOnly -and $Surface -ne 'Normal') { throw 'Surface checks require -ObserveOnly.' }
$root = Split-Path -Parent $PSScriptRoot
$compiler = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if (!(Test-Path -LiteralPath $compiler)) { throw 'This interactive test needs the .NET Framework C# compiler.' }
if (!$TestBinary) {
    $kind = if ($Continuous) { '--lib' } else { '--test','windows_nexa_desktop' }
    $suiteName = if ($Continuous) { 'nexa_core' } else { 'windows_nexa_desktop' }
    $artifacts = & cargo test --manifest-path (Join-Path $root 'Cargo.toml') -p nexa-core --no-default-features --features host-tools @kind --no-run --message-format=json
    if ($LASTEXITCODE -ne 0) { throw 'Could not build the Windows integration test.' }
    $TestBinary = $artifacts | ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.target.name -eq $suiteName -and $_.executable } |
        Select-Object -Last 1 -ExpandProperty executable
}
$TestBinary=(Resolve-Path -LiteralPath $TestBinary).Path
if ($HostStartOnly) {
    $prior=$env:NEXA_HOST_START_TEST
    try {
        $env:NEXA_HOST_START_TEST='1'
        foreach ($case in @('start_flow::start_from_read_only_host_uses_only_the_global_win_key',
                            'start_flow::start_from_excluded_control_bar_keeps_text_blocked')) {
            if (!(& $TestBinary --list --ignored | Select-String -SimpleMatch $case)) { throw "Missing desktop test $case." }
            & $TestBinary --ignored --exact $case --nocapture
            if ($LASTEXITCODE -ne 0) { throw 'Host Start regression. No further input.' }
        }
    } finally { $env:NEXA_HOST_START_TEST=$prior }
    return
}
$name='NexaForm'+[guid]::NewGuid().ToString('N')
$dir=Join-Path ([IO.Path]::GetTempPath()) $name
New-Item -ItemType Directory -Path $dir | Out-Null
$prior=$env:NEXA_DESKTOP_FIXTURE
$env:NEXA_DESKTOP_FIXTURE=$dir
$source=Join-Path $dir 'Form.cs'
$program=Join-Path $dir "$name.exe"
Set-Content -LiteralPath (Join-Path $dir 'name') -Value $name -Encoding ascii
@'
using System;
using System.Diagnostics;
using System.IO;
using System.Windows.Forms;
using System.Drawing;
using System.Runtime.InteropServices;
class OutsideMarker:Form {
    protected override bool ShowWithoutActivation {get{return true;}}
}
class Fixture:Form{
    [DllImport("user32.dll")]static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")]static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")]static extern bool SetForegroundWindow(IntPtr value);
    [STAThread]static void Main(string[] args){
        SetProcessDpiAwarenessContext((IntPtr)(-4));
        if (args.Length==1) {
            bool reference=args[0]=="reference";
            var window=new Form {
                Text=reference ? "Nexa reference" : "Nexa editor",
                BackColor=reference ? Color.LightSkyBlue : Color.Wheat,
                Size=new Size(650,320),StartPosition=FormStartPosition.CenterScreen
            };
            if (reference && File.Exists("observe-only") && File.ReadAllText("observe-only").Trim()=="MaskedBackdrop") {
                // Empty synthetic password field behind the foreground fixture.
                window.Controls.Add(new TextBox {UseSystemPasswordChar=true, Dock=DockStyle.Top});
            }
            if (reference && File.Exists("continuous")) {
                var screens=Screen.AllScreens;
                var primary=Screen.PrimaryScreen.WorkingArea;
                var work=primary;
                foreach (var s in screens) if (!s.Primary) {work=s.WorkingArea;break;}
                window.StartPosition=FormStartPosition.Manual;
                window.Bounds=new Rectangle(primary.Left+primary.Width/2,primary.Top+primary.Height/3,
                    Math.Min(primary.Width/2-12,650),Math.Min(primary.Height/2,320));
                var marker = new OutsideMarker {
                    StartPosition=FormStartPosition.Manual, FormBorderStyle=FormBorderStyle.None,
                    Bounds=new Rectangle(work.Left+work.Width/12,work.Top+work.Height/5,
                        Math.Min(420,work.Width/3),Math.Min(330,work.Height/2)),
                    BackColor=Color.LightSkyBlue,TopMost=true,ShowInTaskbar=false,Opacity=0.99
                };
                window.Shown += (s,e) => {
                    marker.Show();
                    var center=marker.PointToScreen(new Point(marker.ClientSize.Width/2,marker.ClientSize.Height/2));
                    File.WriteAllText("change-target",center.X+" "+center.Y);
                };
                window.FormClosed += (s,e)=>marker.Close();
                var timer = new System.Windows.Forms.Timer { Interval=40 };
                timer.Tick += (s,e) => {
                    if (!File.Exists("change")) return;
                    timer.Stop();
                    marker.BackColor=Color.DarkGreen;
                    marker.Refresh();
                };
                timer.Start();
            }
            if (reference && File.Exists("manual")) {
                var start = new Button { Text="Start Nexa fixture test", Dock=DockStyle.Fill };
                start.Click += (s,e) => {
                    if (GetForegroundWindow()==window.Handle) {
                        start.Enabled=false;
                        File.WriteAllText("ready", "1");
                    }
                };
                window.Controls.Add(start);
            }
            bool background=File.Exists("shell") && File.ReadAllText("shell").Trim()=="Background";
            if (background) window.TopMost=true;
            if (File.Exists("shell") && reference!=background) {
                var work=Screen.PrimaryScreen.WorkingArea;
                window.StartPosition=FormStartPosition.Manual;
                window.Bounds=new Rectangle(work.Left+20, work.Top+20, 320, 180);
                int clicks=0;
                var button=new Button { Dock=DockStyle.Fill, Text="Verify Nexa action", UseVisualStyleBackColor=false };
                if (background) window.Controls.Add(button);
                Control target=background ? (Control)button : window;
                target.Click+=(s,e)=>{
                    window.BackColor=++clicks==1 ? Color.Green : Color.Blue;
                    button.BackColor=window.BackColor;
                    File.WriteAllText("count", clicks.ToString());
                };
            }
            window.Shown+=(s,e)=>{
                window.Activate();
                if ((File.Exists("cross-app") || (reference && File.Exists("start-only"))) && GetForegroundWindow()!=window.Handle)
                    SetForegroundWindow(window.Handle);
                File.WriteAllText(reference ? "reference" : "editor",
                    window.Handle.ToInt64()+" "+Process.GetCurrentProcess().Id);
            };
            Application.Run(window);
            return;
        }
        Application.Run(new Fixture());
    }
    public Fixture(){
        Text="Nexa isolated desktop input test";
        Size=new Size(860,360);
        StartPosition=FormStartPosition.CenterScreen;
        var editor=new TextBox {Multiline=true, Dock=DockStyle.Fill, AcceptsReturn=true};
        if (File.Exists("observe-only")) {
            editor.BackColor=Color.FromArgb(24,183,131);
            editor.ReadOnly=true;
            if (File.ReadAllText("observe-only").Trim()=="Layered") Opacity=0.99;
        }
        Controls.Add(editor);
        // Observe only movements delivered to this disposable editor.
        var path=new System.Collections.Generic.List<string>();
        var clock=Stopwatch.StartNew();
        bool measured=false;
        editor.MouseDown+=(s,e)=>{
            if (!measured && File.Exists("measure") && GetForegroundWindow()==Handle){
                measured=true;
                var down=editor.PointToScreen(e.Location);
                var cursor=System.Windows.Forms.Cursor.Position;
                path.Add(clock.ElapsedMilliseconds+" "+down.X+" "+down.Y+" "+cursor.X+" "+cursor.Y);
                File.WriteAllLines("trajectory",path);
            }
            if((Control.ModifierKeys & Keys.Control)!=0)
                File.WriteAllText("ctrl-click","observed");
        };
        editor.MouseMove+=(s,e)=>{
            if(!measured && path.Count<128 && GetForegroundWindow()==Handle && File.Exists("measure")){
                var step=editor.PointToScreen(e.Location);
                path.Add(clock.ElapsedMilliseconds+" "+step.X+" "+step.Y);
            }
            if(e.Button==MouseButtons.Left && (Control.ModifierKeys & Keys.Shift)!=0)
                File.WriteAllText("shift-drag","observed");
        };
        int submitted=0;
        editor.KeyDown+=(s,e)=>{
            if(e.KeyCode==Keys.Enter){
                if(e.Shift){
                    File.WriteAllText("shift-enter","observed");
                    return;
                }
                e.SuppressKeyPress=true;
                File.WriteAllText("receipt",(++submitted)+" "+editor.Text);
            }
        };
        Shown+=(s,e)=>{
            var p=editor.PointToScreen(new Point(editor.Width/2,editor.Height/2));
            var from=editor.PointToScreen(new Point(editor.Width/6,editor.Height/5));
            // Publish physical coordinates. A desktop and an explicit active
            // display have different origins and image scales on multi-DPI PCs.
            File.WriteAllText("motion-target",from.X+" "+from.Y+" "+p.X+" "+p.Y);
            if (File.Exists("continuous")) WindowState=FormWindowState.Minimized;
            else { Activate(); Refresh(); }
            File.WriteAllText("editor",Handle.ToInt64()+" "+Process.GetCurrentProcess().Id);
        };
        // Wait until all typing has finished. Only bring up the second
        // independent switcher entry if this fixture is still foreground.
        var switchTest=new Timer {Interval=50};
        switchTest.Tick+=(s,e)=>{
            if (!File.Exists("start-switch")) return;
            switchTest.Stop();
            if (GetForegroundWindow()!=Handle) return;
            var other=new Form {
                Text="Nexa switch destination", Size=new Size(560,230),
                BackColor=Color.LightSkyBlue, StartPosition=FormStartPosition.CenterScreen,
                ShowInTaskbar=true
            };
            other.FormClosed+=(sender,args)=>Close();
            other.Show();
            other.Activate();
            File.WriteAllText("windows", Handle.ToInt64()+" "+other.Handle.ToInt64());
        };
        switchTest.Start();
    }
}
'@ | Set-Content -LiteralPath $source -Encoding ascii
$fixture=$null
$reference=$null
try {
    & $compiler /nologo /target:winexe /r:System.Windows.Forms.dll /r:System.Drawing.dll "/out:$program" $source
    if ($LASTEXITCODE -ne 0) { throw 'Could not compile the disposable form.' }
    $other = Join-Path $dir "Reference$name.exe"
    if ($ObserveOnly) { Set-Content -LiteralPath (Join-Path $dir 'observe-only') -Value $Surface -Encoding ascii }
    if ($Continuous) { Set-Content -LiteralPath (Join-Path $dir 'continuous') -Value 1 -Encoding ascii }
    if ($CrossAppOnly) { Set-Content -LiteralPath (Join-Path $dir 'cross-app') -Value 1 -Encoding ascii }
    if ($StartOnly) { Set-Content -LiteralPath (Join-Path $dir 'start-only') -Value 1 -Encoding ascii }
    if ($ShellOnly) { Set-Content -LiteralPath (Join-Path $dir 'shell') -Value $ShellOnly -Encoding ascii }
    if ($WaitForStart) { Set-Content -LiteralPath (Join-Path $dir 'manual') -Value '1' -Encoding ascii }
    Copy-Item -LiteralPath $program -Destination $other
    # Observation starts with the marker in front of the private backdrop.
    # The input tests instead start on the reference and switch between the
    # two verified task-switcher entries, never by executable name.
    $order = if ($ObserveOnly) { 'reference','editor' } else { 'editor','reference' }
    foreach ($role in $order) {
        if ($role -eq 'reference') {
            $reference=Start-Process -FilePath $other -ArgumentList 'reference' -WorkingDirectory $dir -PassThru
            $app = $reference
        } else {
            $options = @{FilePath=$program;WorkingDirectory=$dir;PassThru=$true}
            if ($CrossAppOnly -or $ShellOnly -eq 'Background') { $options.ArgumentList = 'editor' }
            $fixture=Start-Process @options
            $app = $fixture
        }
        $ready = Join-Path $dir $role
        for ($attempt=0;$attempt -lt 60 -and !(Test-Path -LiteralPath $ready);$attempt++) {
            Start-Sleep -Milliseconds 100
        }
        if ($app.HasExited -or !(Test-Path -LiteralPath $ready) -or
            (Get-Content -LiteralPath $ready -Raw).Trim().Split(' ')[1] -ne "$($app.Id)") {
            throw "Could not verify the $role process."
        }
        if ($CrossAppOnly) {
            # Establish both verified switcher entries before the test.
            # No synthetic key or click is used to acquire focus.
            Add-Type -AssemblyName UIAutomationClient
            $handle=[IntPtr]::new([long]((Get-Content -LiteralPath $ready -Raw).Trim().Split(' ')[0]))
            $element=[System.Windows.Automation.AutomationElement]::FromHandle($handle)
            if ($app.HasExited -or $element.Current.ProcessId -ne $app.Id) { throw 'The switch fixture changed.' }
            if (!$element.Current.HasKeyboardFocus) {
                try { $element.SetFocus() } catch [System.InvalidOperationException] {}
            }
            Start-Sleep -Milliseconds 200
        }
        if ($WaitForStart -and $role -eq 'reference') {
            for ($attempt=0;$attempt -lt 900 -and !$reference.HasExited -and !(Test-Path -LiteralPath (Join-Path $dir 'ready'));$attempt++) {
                Start-Sleep -Milliseconds 100
            }
            if ($reference.HasExited -or !(Test-Path -LiteralPath (Join-Path $dir 'ready'))) { throw 'The fixture was not activated.' }
        }
    }
    if ($Continuous) {
        Set-Content -LiteralPath (Join-Path $dir 'reference-pid') -Value $reference.Id -Encoding ascii
        $case='tools::computer_use_tool::fast_live::continuous::tests::fast_continuous_observes_private_fixture_change'
        if ($ControllerFollow) { $case='agent::turn_loop::desktop_follow::tests::fast_continuous_refreshes_the_model_image_without_another_tool' }
        if (!(& $TestBinary --list --ignored | Select-String -SimpleMatch $case)) { throw 'Missing continuous desktop test.' }
        & $TestBinary --ignored --exact $case --nocapture
        if ($LASTEXITCODE -ne 0) { throw 'Continuous desktop regression' }
        return
    }
    if ($StartOnly) {
        # A background test runner may not obtain keyboard focus on show.
        # Focus only the disposable reference; Rust rechecks its exact HWND
        # and PID before it can press the Windows key.
        Add-Type -AssemblyName UIAutomationClient
        $reference.Refresh()
        $handle=$reference.MainWindowHandle
        if ($reference.HasExited -or !$handle) { throw 'Reference unavailable.' }
        $element=[System.Windows.Automation.AutomationElement]::FromHandle($handle)
        if ($element.Current.ProcessId -ne $reference.Id) { throw 'Reference owner changed.' }
        if (!$WaitForStart -and !$element.Current.HasKeyboardFocus) {
            try { $element.SetFocus() } catch [System.InvalidOperationException] {}
        }
        Start-Sleep -Milliseconds 350
        $case='start_flow::visual_start_and_search_require_three_distinct_images'
        if ($ShellOnly) { $case='start_flow::shell_then_two_clicks_in_a_visible_fixture' }
    } elseif ($ObserveOnly) {
        $case='foreground_fixture_reads_without_model_or_app_input'
    } elseif ($CrossAppOnly) {
        $case='alt_tab_between_two_disposable_applications'
    } else {
        $case='one_tool_switches_and_types_into_a_verified_fixture'
    }
    if (!(& $TestBinary --list --ignored | Select-String -SimpleMatch $case)) { throw "Missing desktop test $case." }
    & $TestBinary --ignored --exact $case --nocapture
    if ($LASTEXITCODE -ne 0) { throw 'Desktop session regression' }
} finally {
    if ($reference -and !$reference.HasExited) {
        [void]$reference.CloseMainWindow()
        [void]$reference.WaitForExit(2000)
    }
    if ($fixture -and !$fixture.HasExited) {
        [void]$fixture.CloseMainWindow()
        [void]$fixture.WaitForExit(2000)
    }
    $env:NEXA_DESKTOP_FIXTURE=$prior
    if ($StartOnly -and (Test-Path -LiteralPath (Join-Path $dir 'start-only'))) {
        Remove-Item -LiteralPath (Join-Path $dir 'start-only')
    }
    if ($ShellOnly) {
        foreach ($file in @('count','shell')) {
            $path=Join-Path $dir $file
            if (Test-Path -LiteralPath $path -PathType Leaf) { Remove-Item -LiteralPath $path }
        }
    }
    if ((!$fixture -or $fixture.HasExited) -and (!$reference -or $reference.HasExited) -and (Get-Item -LiteralPath $dir).FullName -eq [IO.Path]::GetFullPath($dir)) {
        foreach ($file in @('name','Form.cs',"$name.exe","Reference$name.exe",'editor','reference','target','receipt','shift-enter','ctrl-click','shift-drag','start-switch','windows','motion-target','measure','trajectory','manual','ready','observe-only','continuous','cross-app','reference-pid','change','change-target')) {
            $item=Join-Path $dir $file
            if (Test-Path -LiteralPath $item -PathType Leaf) { Remove-Item -LiteralPath $item }
        }
        if (!(Get-ChildItem -LiteralPath $dir -Force)) { Remove-Item -LiteralPath $dir }
    }
}
