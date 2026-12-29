# Opt-in Windows pointer regression. Only a disposable chat-like WinForms
# control receives input. No accounts, real chats, providers or network.
param([string]$TestBinary, [switch]$PopupOnly, [switch]$Grid)
$ErrorActionPreference = 'Stop'
if ($PopupOnly -and $Grid) { throw 'Use a separate fixture for each surface.' }
$case = 'pointer_flow::chat_hover_clicks_double_click_and_wheel'
if ($PopupOnly) { $case = 'pointer_flow::transient_notice_receives_one_click_without_taking_focus' }
$compiler = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if (!$TestBinary) {
    $root = Split-Path -Parent $PSScriptRoot
    $build = & cargo test --manifest-path (Join-Path $root 'Cargo.toml') -p nexa-core --no-default-features --features host-tools --test windows_nexa_desktop --no-run --message-format=json
    if ($LASTEXITCODE) { throw 'Could not build desktop tests.' }
    $TestBinary = $build | ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.target.name -eq 'windows_nexa_desktop' -and $_.executable } |
        Select-Object -Last 1 -ExpandProperty executable
}
$TestBinary = (Resolve-Path -LiteralPath $TestBinary).Path
if (!(& $TestBinary --list --ignored | Select-String -SimpleMatch $case)) { throw 'Missing pointer regression.' }
$tag = 'NexaPointer' + [guid]::NewGuid().ToString('N')
$dir = Join-Path ([IO.Path]::GetTempPath()) $tag
$source = Join-Path $dir 'Chat.cs'
$program = Join-Path $dir 'Chat.exe'
$prior = $env:NEXA_POINTER_FIXTURE
$app = $null
New-Item -ItemType Directory -Path $dir | Out-Null
try {
    if ($PopupOnly) { Set-Content -LiteralPath (Join-Path $dir 'popup-only') -Value 1 -Encoding ascii }
    if ($Grid) { Set-Content -LiteralPath (Join-Path $dir 'grid') -Value 1 -Encoding ascii }
    @'
using System;
using System.IO;
using System.Drawing;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Windows.Forms;

// An uncaptioned, nonactivating top-level notification. Its entire hit
// area is backed by the disposable owner, away from the real taskbar.
class Notice : NativeWindow {
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool ShowWindow(IntPtr window,int state);
    [DllImport("user32.dll")] static extern bool InvalidateRect(IntPtr window,IntPtr rect,bool erase);
    [DllImport("user32.dll")] static extern bool UpdateWindow(IntPtr window);
    int down, up;
    readonly Form parent;
    readonly Timer lifetime=new Timer { Interval=8000 };
    readonly Point origin;
    Color fill=Color.FromArgb(43,91,198);
    public Notice(Form owner) {
        parent=owner;
        origin=owner.PointToScreen(new Point(400,260));
        CreateHandle(new CreateParams {
            Caption="", Parent=owner.Handle,
            Style=unchecked((int)0x80000000), // WS_POPUP
            ExStyle=0x08000088, // NOACTIVATE | TOOLWINDOW | TOPMOST
            X=origin.X, Y=origin.Y, Width=280, Height=140
        });
        lifetime.Tick+=delegate { lifetime.Stop(); File.WriteAllText("lost","expired"); DestroyHandle(); };
    }
    void PaintNow() {
        InvalidateRect(Handle,IntPtr.Zero,false);
        UpdateWindow(Handle);
    }
    public void Present() {
        ShowWindow(Handle,4); // SW_SHOWNOACTIVATE
        PaintNow();
        lifetime.Start();
        File.WriteAllText("point",(origin.X+140)+" "+(origin.Y+70));
        File.WriteAllText("popup.tmp",Handle.ToInt64()+" "+Process.GetCurrentProcess().Id);
        File.Move("popup.tmp","popup");
    }
    protected override void WndProc(ref Message m) {
        if (m.Msg==0x21) { m.Result=(IntPtr)3; return; } // MA_NOACTIVATE
        if (m.Msg==0x0F) {
            base.WndProc(ref m);
            using(var g=Graphics.FromHwnd(Handle)) g.Clear(fill);
            return;
        }
        if (m.Msg==0x201 || m.Msg==0x202 || m.Msg==0x203) {
            int pt=(int)m.LParam;
            bool release=m.Msg==0x202;
            if (release) up++; else down++;
            if (GetForegroundWindow()!=parent.Handle || Math.Abs((short)pt-140)>15 ||
                Math.Abs((short)(pt>>16)-70)>15 || down!=1 || up!=(release ? 1 : 0)) {
                File.WriteAllText("lost","unexpected-button");
                return;
            }
            File.AppendAllText("buttons",release ? "up\n" : "down\n");
            if (release) { fill=Color.FromArgb(31,165,112); PaintNow(); }
            m.Result=IntPtr.Zero;
            return;
        }
        base.WndProc(ref m);
    }
}

class Chat : Control {
    [DllImport("dwmapi.dll")] static extern int DwmFlush();
    readonly bool grid=File.Exists("grid");
    int cell=0, round=0;
    long presented, reaction;
    void Present() {
        Refresh();
        if(DwmFlush()!=0) File.WriteAllText("lost","compositor");
        presented=Stopwatch.GetTimestamp();
    }
    bool Hit(MouseEventArgs e) {
        return e.Button==MouseButtons.Left && GetForegroundWindow()==FindForm().Handle &&
            Math.Abs(e.X-(110+160*(cell%4)))<40 && Math.Abs(e.Y-(80+130*(cell/4)))<40;
    }
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32.dll")] static extern IntPtr SendMessage(IntPtr w,int m,IntPtr a,IntPtr b);
    [DllImport("user32.dll")] static extern short GetAsyncKeyState(int key);
    [DllImport("user32.dll")] static extern bool GetLastInputInfo(ref LastInput input);
    [StructLayout(LayoutKind.Sequential)] struct LastInput { public uint size,tick; }
    [StructLayout(LayoutKind.Sequential)] struct MousePacket {
        public int x,y; public uint data,flags,time; public UIntPtr extra;
    }
    [StructLayout(LayoutKind.Sequential)] struct MouseInput {
        public uint kind; public MousePacket packet;
        public MouseInput(uint flags) {kind=0; packet=new MousePacket {flags=flags};}
    }
    [DllImport("user32.dll")] static extern uint SendInput(uint n,MouseInput[] events,int size);
    static bool NoKeys() {
        foreach(int key in new int[]{1,2,4,5,6,16,17,18,91,92}) if(GetAsyncKeyState(key)<0) return false;
        return true;
    }
    // Foreground locking can leave the Windows taskbar focused. Only a
    // verified caption of this disposable form may receive the setup click.
    static void FocusFixture(Form f) {
        IntPtr window=f.Handle, prior=GetForegroundWindow();
        LastInput idle=new LastInput{size=8};
        if (prior==window || !GetLastInputInfo(ref idle) || unchecked((uint)Environment.TickCount-idle.tick)<10000 || !NoKeys()) return;
        Point p=new Point(f.Left+f.Width/2, (f.Top+f.PointToScreen(Point.Empty).Y)/2);
        IntPtr packed=(IntPtr)((p.X & 65535) | (p.Y << 16));
        if(WindowFromPoint(p)!=window || SendMessage(window,0x84,IntPtr.Zero,packed)!=(IntPtr)2) {
            File.WriteAllText("lost",WindowFromPoint(p)!=window?"covered":"caption");return;
        }
        Cursor.Position=p;
        if(Cursor.Position!=p || WindowFromPoint(p)!=window || GetForegroundWindow()!=prior || !NoKeys() ||
            SendMessage(window,0x84,IntPtr.Zero,packed)!=(IntPtr)2 || WindowFromPoint(p)!=window || Cursor.Position!=p) {File.WriteAllText("lost","changed");return;}
        MouseInput[] events={new MouseInput(2),new MouseInput(4)};
        int size=Marshal.SizeOf(typeof(MouseInput));
        uint accepted=SendInput(2,events,size);
        if(accepted==1) SendInput(1,new MouseInput[]{events[1]},size);
        if(accepted!=2) File.WriteAllText("lost","setup");
    }
    int hover=-1, leftDown, leftUp, rightDown, rightUp, doubles, wheels, first,
        downRow=-1, upRow=-1, doubleRow=-1;
    int Row(Point p) {
        return p.X >= 12 && p.X < 276 && p.Y >= 10 && p.Y < 410 ? (p.Y-10)/80 : -1;
    }
    void Record(string action) {
        if (GetForegroundWindow()!=FindForm().Handle) { File.WriteAllText("lost",action=="ready" ? "initial-focus":"focus"); return; }
        Refresh();
        File.AppendAllText("events",action+" "+hover+" "+leftDown+" "+leftUp+" "+rightDown+" "+
            rightUp+" "+doubles+" "+wheels+" "+first+" "+downRow+" "+upRow+" "+doubleRow+"\n");
    }
    Chat() {
        Dock=DockStyle.Fill;
        BackColor=Color.White;
        DoubleBuffered=true;
        if(grid) {
            MouseDown+=(s,e)=>{
                var now=Stopwatch.GetTimestamp();
                if(!Hit(e) || presented==0 || reaction!=0) {File.WriteAllText("lost","down"); return;}
                reaction=(now-presented)*1000000/Stopwatch.Frequency;
            };
            MouseUp+=(s,e)=>{
                if(!Hit(e) || reaction<=0) {File.WriteAllText("lost","up"); return;}
                File.AppendAllText("hits",round+" "+cell+" "+reaction+"\n");
                reaction=0;
                round++;
                cell=(cell+5)%12;
                Present();
            };
            return;
        }
        SetStyle(ControlStyles.StandardDoubleClick|ControlStyles.StandardClick|ControlStyles.Selectable,true);
        MouseMove += (s,e) => {
            int next=Row(e.Location);
            if (hover!=next) { hover=next; if(File.Exists("window")) Record("hover"); }
        };
        MouseDown += (s,e) => {
            if (File.Exists("popup-only")) {File.WriteAllText("lost","1");return;}
            downRow=Row(e.Location);
            if(e.Button==MouseButtons.Left) leftDown++;
            if(e.Button==MouseButtons.Right) rightDown++;
            Record("down");
        };
        MouseUp += (s,e) => {
            upRow=Row(e.Location);
            if(e.Button==MouseButtons.Left) leftUp++;
            if(e.Button==MouseButtons.Right) rightUp++;
            Record("up");
        };
        MouseDoubleClick += (s,e) => { doubles++; doubleRow=Row(e.Location); Record("double"); };
        MouseWheel += (s,e) => {
            if(e.X<300 || e.X>=700 || e.Y<0 || e.Y>=420) { File.WriteAllText("lost","1"); return; }
            // Windows can combine several detents into one WM_MOUSEWHEEL.
            // Count all detents at the receiver as well as their signed
            // effect on the list. The log still records every message.
            if(e.Delta==0 || e.Delta%120!=0) {File.WriteAllText("lost","1");return;}
            wheels+=Math.Abs(e.Delta)/120;
            first=Math.Max(0,Math.Min(18,first-e.Delta/120));
            Record("wheel");
        };
    }
    protected override void OnPaint(PaintEventArgs e) {
        base.OnPaint(e);
        if(grid) {
            for(int i=0;i<12;i++) {
                var brush=i==cell ? Brushes.DarkViolet : Brushes.LightGray;
                e.Graphics.FillRectangle(brush,60+160*(i%4),30+130*(i/4),100,100);
            }
            return;
        }
        for(int i=0;i<5;i++) {
            var color=i==hover ? Color.FromArgb(32,165,112) : Color.FromArgb(232,235,240);
            using(var brush=new SolidBrush(color)) e.Graphics.FillRectangle(brush,12,10+i*80,264,76);
            e.Graphics.DrawString("Contact "+(i+1),Font,Brushes.Black,30,38+i*80);
        }
        // Wheel input changes the actual message list. The first visible
        // bubble is sampled independently from the numbered desktop image.
        for(int i=0;i<5;i++) {
            int message=i+first;
            var color=message%2==0 ? Color.FromArgb(66,95,202) : Color.FromArgb(211,106,32);
            using(var brush=new SolidBrush(color)) e.Graphics.FillRectangle(brush,320,10+i*80,362,68);
            e.Graphics.DrawString("Sample message "+message,Font,Brushes.White,345,33+i*80);
        }
    }
    [STAThread] static void Main() {
        if(!SetProcessDpiAwarenessContext((IntPtr)(-4))) return;
        var f=new Form { Text=new DirectoryInfo(Environment.CurrentDirectory).Name,
            StartPosition=FormStartPosition.CenterScreen, FormBorderStyle=FormBorderStyle.FixedSingle,
            AutoScaleMode=AutoScaleMode.None, MaximizeBox=false, ClientSize=new Size(700,420) };
        var chat=new Chat();
        f.Controls.Add(chat);
        if (chat.grid) f.TopMost=true;
        if (File.Exists("popup-only")) {
            var area=Screen.PrimaryScreen.WorkingArea;
            f.StartPosition=FormStartPosition.Manual;
            f.Location=new Point(area.Right-f.Width-10,area.Bottom-f.Height-10);
            f.TopMost=true;
            var trigger=new Timer { Interval=25 };
            trigger.Tick+=delegate {
                if (!File.Exists("show")) return;
                trigger.Stop();
                if (GetForegroundWindow()!=f.Handle) { File.WriteAllText("lost","1"); return; }
                new Notice(f).Present();
            };
            f.Deactivate+=delegate { if (File.Exists("show")) File.WriteAllText("lost",File.Exists("popup")?"deactivated":"opening"); };
            trigger.Start();
        }
        f.Shown+=delegate {
            f.Activate();
            if (GetForegroundWindow()!=f.Handle) SetForegroundWindow(f.Handle);
            chat.Focus();
            var activation=new Timer {Interval=320};
            activation.Tick+=delegate {
            activation.Stop();
            if ((chat.grid || File.Exists("popup-only")) && GetForegroundWindow()!=f.Handle) FocusFixture(f);
            var p=chat.PointToScreen(Point.Empty);
            if (chat.grid) {
                // UI Automation may still be bringing this exact form to
                // the foreground. Never manufacture a focus-loss receipt
                // before the first target has actually been presented.
                var ready = new Timer { Interval=30 };
                ready.Tick+=delegate {
                    if(GetForegroundWindow()!=f.Handle) return;
                    ready.Stop();
                    chat.Present();
                    chat.Record("ready");
                };
                ready.Start();
            } else if (!File.Exists("popup-only") || GetForegroundWindow()==f.Handle) chat.Record("ready");
            File.WriteAllText("origin",p.X+" "+p.Y);
            File.WriteAllText("window.tmp",f.Handle.ToInt64()+" "+Process.GetCurrentProcess().Id);
            File.Move("window.tmp","window");
            };
            activation.Start();
        };
        var end=new Timer { Interval=chat.grid ? 180000 : 60000 };
        end.Tick+=delegate { f.Close(); };
        end.Start();
        Application.Run(f);
    }
}
'@ | Set-Content -LiteralPath $source -Encoding ascii
    & $compiler /nologo /target:winexe /r:System.Windows.Forms.dll /r:System.Drawing.dll "/out:$program" $source
    if ($LASTEXITCODE) { throw 'Could not compile the temporary chat.' }
    # This is the visible interactive target, not a background helper.
    $app = Start-Process -FilePath $program -WorkingDirectory $dir -PassThru
    $ready = Join-Path $dir 'window'
    for ($i=0; $i -lt 75 -and !$app.HasExited -and !(Test-Path -LiteralPath $ready); $i++) {
        Start-Sleep -Milliseconds 80
    }
    if ($app.HasExited -or !(Test-Path -LiteralPath $ready) -or
        (Get-Content -LiteralPath $ready -Raw).Trim().Split(' ')[1] -ne "$($app.Id)") {
        throw 'Could not verify the disposable chat.'
    }
    if ($PopupOnly -or $Grid) {
        # Show can return before Windows grants focus. Set focus only on
        # our temporary owner. The test independently checks HWND + PID
        # before creating the notification and again before dispatch.
        Add-Type -AssemblyName UIAutomationClient
        $main=[IntPtr]::new([long]((Get-Content -LiteralPath $ready -Raw).Trim().Split(' ')[0]))
        $element=[System.Windows.Automation.AutomationElement]::FromHandle($main)
        if ($app.HasExited -or $element.Current.ProcessId -ne $app.Id -or $element.Current.Name -ne $tag) {
            throw 'Temporary notification owner changed.'
        }
        if (!$element.Current.HasKeyboardFocus) {
            try { $element.SetFocus() } catch [System.InvalidOperationException] {}
        }
        Start-Sleep -Milliseconds 200
    }
    if ($Grid) {
        for ($i=0; $i -lt 20 -and !(Test-Path -LiteralPath (Join-Path $dir 'events')); $i++) {
            Start-Sleep -Milliseconds 50
        }
        if (!(Test-Path -LiteralPath (Join-Path $dir 'events'))) {
            $failed=Join-Path $dir 'lost'
            if (Test-Path -LiteralPath $failed) {
                $reason=(Get-Content -LiteralPath $failed -Raw).Trim()
                if ($reason -in 'covered','caption','changed','setup','focus','initial-focus','compositor') {
                    throw "Grid focus check failed: $reason"
                }
            }
            throw 'Grid never acquired the foreground. No control input sent.'
        }
    }
    $env:NEXA_POINTER_FIXTURE = $dir
    & $TestBinary --ignored --exact $case --nocapture
    if ($LASTEXITCODE) {
        if ($Grid -and (Test-Path -LiteralPath (Join-Path $dir 'lost'))) {
            $why=(Get-Content -LiteralPath (Join-Path $dir 'lost') -Raw).Trim()
            if ($why -in 'down','up','compositor','focus','initial-focus') {Write-Output "Grid aborted: $why"}
        }
        if ($PopupOnly) {
            $failure=Join-Path $dir 'lost'
            if (Test-Path -LiteralPath $failure) {
                $flag=(Get-Content -LiteralPath $failure -Raw).Trim()
                if ($flag -in 'deactivated','expired','unexpected-button','opening','initial-focus','focus','covered','caption','changed','setup','1') {Write-Output "Temporary window check: $flag"}
            }
            foreach ($item in 'show','popup','buttons') {
                if (Test-Path -LiteralPath (Join-Path $dir $item)) {Write-Output "Reached test event $item"}
            }
        }
        throw 'Pointer regression. No input was retried.'
    }
} finally {
    $env:NEXA_POINTER_FIXTURE = $prior
    if ($app -and !$app.HasExited) {
        [void]$app.CloseMainWindow()
        [void]$app.WaitForExit(2500)
    }
    if ((!$app -or $app.HasExited) -and (Get-Item -LiteralPath $dir).FullName -eq [IO.Path]::GetFullPath($dir)) {
        foreach($file in 'Chat.cs','Chat.exe','events','origin','window','window.tmp','lost','popup-only','show','popup.tmp','popup','point','buttons','grid','hits') {
            $item=Join-Path $dir $file
            if (Test-Path -LiteralPath $item -PathType Leaf) { Remove-Item -LiteralPath $item }
        }
        if (!(Get-ChildItem -LiteralPath $dir -Force)) { Remove-Item -LiteralPath $dir }
    }
}
