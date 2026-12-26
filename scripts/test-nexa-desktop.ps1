# Interactive Windows checkout test. The temporary editor records input
# receipts locally. It has no network, messaging or browser dependency.
param([string]$TestBinary, [switch]$CrossAppOnly, [switch]$WaitForStart)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$compiler = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if (!(Test-Path -LiteralPath $compiler)) { throw 'This interactive test needs the .NET Framework C# compiler.' }
if (!$TestBinary) {
    $artifacts = & cargo test --manifest-path (Join-Path $root 'Cargo.toml') -p nexa-core --no-default-features --features host-tools --test windows_nexa_desktop --no-run --message-format=json
    if ($LASTEXITCODE -ne 0) { throw 'Could not build the Windows integration test.' }
    $TestBinary = $artifacts | ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.target.name -eq 'windows_nexa_desktop' -and $_.executable } |
        Select-Object -Last 1 -ExpandProperty executable
}
$TestBinary=(Resolve-Path -LiteralPath $TestBinary).Path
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
class Fixture:Form{
    [DllImport("user32.dll")]static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")]static extern IntPtr GetForegroundWindow();
    [STAThread]static void Main(string[] args){
        SetProcessDpiAwarenessContext((IntPtr)(-4));
        if (args.Length==1) {
            bool reference=args[0]=="reference";
            var window=new Form {
                Text=reference ? "Nexa reference" : "Nexa editor",
                BackColor=reference ? Color.LightSkyBlue : Color.Wheat,
                Size=new Size(650,320),StartPosition=FormStartPosition.CenterScreen
            };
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
            window.Shown+=(s,e)=>{
                window.Activate();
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
            var area=Screen.FromControl(this).Bounds;
            var p=editor.PointToScreen(new Point(editor.Width/2,editor.Height/2));
            var scale=Math.Min(1.0,Math.Min(1280.0/area.Width,1242.0/area.Height));
            var height=Math.Round(area.Height*scale);
            int x=(int)Math.Round(1000.0*(p.X-area.Left)/(area.Width-1));
            int y=(int)Math.Round(1000.0*((p.Y-area.Top)*(height-1)/(area.Height-1)+38)/(height+37));
            var from=editor.PointToScreen(new Point(editor.Width/6,editor.Height/5));
            int sx=(int)Math.Round(1000.0*(from.X-area.Left)/(area.Width-1));
            int sy=(int)Math.Round(1000.0*((from.Y-area.Top)*(height-1)/(area.Height-1)+38)/(height+37));
            int tolerance=2+(Math.Max(area.Width,area.Height)+999)/1000;
            File.WriteAllText("motion-target",sx+" "+sy+" "+p.X+" "+p.Y+" "+tolerance);
            WindowState=FormWindowState.Minimized;
            File.WriteAllText("target",Process.GetCurrentProcess().Id+" "+x+" "+y);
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
    if ($WaitForStart) { Set-Content -LiteralPath (Join-Path $dir 'manual') -Value '1' -Encoding ascii }
    Copy-Item -LiteralPath $program -Destination $other
    if ($CrossAppOnly) {
        # Use two visible applications with distinct executable names. The
        # test verifies both PIDs and the switch order before any shortcut.
        $fixture=Start-Process -FilePath $program -ArgumentList 'editor' -WorkingDirectory $dir -PassThru
        for ($attempt=0;$attempt -lt 60 -and !(Test-Path -LiteralPath (Join-Path $dir 'editor'));$attempt++) {
            Start-Sleep -Milliseconds 100
        }
        if ($fixture.HasExited -or !(Test-Path -LiteralPath (Join-Path $dir 'editor'))) { throw 'Editor did not initialize.' }
    } else {
        $fixture=Start-Process -FilePath $program -WorkingDirectory $dir -PassThru
        for ($attempt=0;$attempt -lt 60 -and !(Test-Path -LiteralPath (Join-Path $dir 'target'));$attempt++) {
            Start-Sleep -Milliseconds 100
        }
        if ($fixture.HasExited -or !(Test-Path -LiteralPath (Join-Path $dir 'target'))) { throw 'Fixture did not initialize.' }
    }
    # Launch a known foreground after the editor has initialized. Otherwise
    # the first observation may see the shell or an unrelated user window.
    $reference=Start-Process -FilePath $other -ArgumentList 'reference' -WorkingDirectory $dir -PassThru
    for ($attempt=0;$attempt -lt 60 -and !(Test-Path -LiteralPath (Join-Path $dir 'reference'));$attempt++) {
        Start-Sleep -Milliseconds 100
    }
    if ($reference.HasExited -or !(Test-Path -LiteralPath (Join-Path $dir 'reference'))) { throw 'Reference did not initialize.' }
    if ($WaitForStart) {
        for ($attempt=0;$attempt -lt 900 -and !$reference.HasExited -and !(Test-Path -LiteralPath (Join-Path $dir 'ready'));$attempt++) {
            Start-Sleep -Milliseconds 100
        }
        if ($reference.HasExited -or !(Test-Path -LiteralPath (Join-Path $dir 'ready'))) { throw 'The fixture was not activated.' }
    }
    if ($CrossAppOnly) {
        & $TestBinary --ignored --exact alt_tab_between_two_disposable_applications --nocapture
        if ($LASTEXITCODE -ne 0) { throw 'Cross-application switch regression' }
        return
    }
    & $TestBinary --ignored --exact one_tool_launches_and_types_into_a_verified_fixture --nocapture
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
    if ((!$fixture -or $fixture.HasExited) -and (!$reference -or $reference.HasExited) -and (Get-Item -LiteralPath $dir).FullName -eq [IO.Path]::GetFullPath($dir)) {
        foreach ($file in @('name','Form.cs',"$name.exe","Reference$name.exe",'editor','reference','target','receipt','shift-enter','ctrl-click','shift-drag','start-switch','windows','motion-target','measure','trajectory','manual','ready')) {
            $item=Join-Path $dir $file
            if (Test-Path -LiteralPath $item -PathType Leaf) { Remove-Item -LiteralPath $item }
        }
        if (!(Get-ChildItem -LiteralPath $dir -Force)) { Remove-Item -LiteralPath $dir }
    }
}
