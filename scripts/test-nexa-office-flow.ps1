# Interactive Windows test. The only two applications are disposable local
# forms. The "send" button records an error and has no delivery implementation.
param([string]$TestBinary)
$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$compiler = Join-Path $env:WINDIR 'Microsoft.NET\Framework64\v4.0.30319\csc.exe'
if (!(Test-Path -LiteralPath $compiler)) { throw 'The .NET Framework C# compiler is required.' }
if (!$TestBinary) {
    $artifacts = & cargo test --manifest-path (Join-Path $root 'Cargo.toml') -p nexa-core --no-default-features --features host-tools --test windows_nexa_desktop --no-run --message-format=json
    if ($LASTEXITCODE -ne 0) { throw 'Could not build the desktop integration tests.' }
    $TestBinary = $artifacts | ForEach-Object { $_ | ConvertFrom-Json } |
        Where-Object { $_.target.name -eq 'windows_nexa_desktop' -and $_.executable } |
        Select-Object -Last 1 -ExpandProperty executable
}
$TestBinary = (Resolve-Path -LiteralPath $TestBinary).Path
$case = 'office_flow::guide_menu_price_and_unsent_draft'
if (!(& $TestBinary --list --ignored | Select-String -SimpleMatch $case)) { throw 'Missing office flow test.' }

$name = 'NexaOffice' + [guid]::NewGuid().ToString('N')
$dir = Join-Path ([IO.Path]::GetTempPath()) $name
$source = Join-Path $dir 'Office.cs'
$editorExe = Join-Path $dir 'Draft.exe'
$priceExe = Join-Path $dir 'Price.exe'
$price = Get-Random -Minimum 100 -Maximum 1000
$prior = $env:NEXA_OFFICE_FIXTURE
$priceApp = $null
$editorApp = $null

function Wait-NexaOfficeWindow($Process, [string]$Role) {
    $file = Join-Path $dir $Role
    for ($i = 0; $i -lt 75 -and !$Process.HasExited; $i++) {
        if (Test-Path -LiteralPath $file) {
            $fields = (Get-Content -LiteralPath $file -Raw).Trim().Split(' ')
            if ($fields.Length -ne 4 -or [int]$fields[1] -ne $Process.Id) { throw 'Unrecognized fixture.' }
            return
        }
        Start-Sleep -Milliseconds 80
    }
    throw "The $Role fixture did not initialize."
}

New-Item -ItemType Directory -Path $dir | Out-Null
try {
    @'
using System;
using System.IO;
using System.Drawing;
using System.Diagnostics;
using System.Runtime.InteropServices;
using System.Windows.Forms;

class Office : Form {
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    readonly string role;
    int enter, send, rights, chosen;

    [STAThread] static void Main(string[] args) {
        if (!SetProcessDpiAwarenessContext((IntPtr)(-4))) return;
        Application.Run(new Office(args));
    }

    Office(string[] args) {
        role = args[0];
        Text = role + " " + new DirectoryInfo(Environment.CurrentDirectory).Name;
        AutoScaleMode = AutoScaleMode.None;
        ClientSize = new Size(680, 420);
        FormBorderStyle = FormBorderStyle.FixedSingle;
        MaximizeBox = false;
        StartPosition = FormStartPosition.CenterScreen;
        Font = new Font("Segoe UI", 16, GraphicsUnit.Pixel);
        BackColor = Color.White;
        if (role == "price") Price(args[1]); else Editor();
        Shown += delegate {
            Activate();
            Refresh();
            var origin = PointToScreen(Point.Empty);
            File.WriteAllText(role + ".tmp", Handle.ToInt64() + " " +
                Process.GetCurrentProcess().Id + " " + origin.X + " " + origin.Y);
            File.Move(role + ".tmp", role);
        };
        // Even on a harness crash the disposable forms should disappear.
        var expiry = new Timer { Interval = 90000 };
        expiry.Tick += delegate { Close(); };
        expiry.Start();
    }

    protected override bool ProcessCmdKey(ref Message message, Keys keys) {
        if ((keys & Keys.KeyCode) == Keys.Enter) {
            File.WriteAllText(role + "-enter", (++enter).ToString());
            return true;
        }
        return base.ProcessCmdKey(ref message, keys);
    }

    // A random, legible price. Only this process receives the three digits.
    // The Rust test has to recover them from the returned numbered JPEG.
    void Price(string price) {
        var digits = new int[] {63,6,91,79,102,109,125,7,127,111};
        int[] x = {0,52,52,0,-52,-52,0}, y = {-102,-51,51,102,51,-51,0};
        Paint += (s,e) => {
            e.Graphics.DrawString("Current unit price in USD", Font, Brushes.Black, 240, 30);
            for (int i = 0; i < 3; i++) {
                int mask = digits[price[i]-'0'];
                for (int segment = 0; segment < 7; segment++) {
                    if ((mask & (1 << segment)) == 0) continue;
                    int w = x[segment] == 0 ? 78 : 26, h = x[segment] == 0 ? 26 : 76;
                    e.Graphics.FillRectangle(Brushes.Black, 180 + 160*i + x[segment] - w/2,
                        210 + y[segment] - h/2, w, h);
                }
            }
        };
    }

    void Editor() {
        var header = new Panel { Bounds = new Rectangle(20,20,640,120), BackColor = Color.FromArgb(223,117,44) };
        var editor = new TextBox { Bounds = new Rectangle(20,180,640,140), Multiline = true, AcceptsReturn = false };
        var status = new Panel { Bounds = new Rectangle(20,350,180,48), BackColor = Color.LightGray };
        var sendButton = new Button { Bounds = new Rectangle(480,350,180,48), Text = "Send (test only)" };
        Controls.AddRange(new Control[] { header, editor, status, sendButton });
        header.Paint += (s,e) => e.Graphics.DrawString(chosen == 0 ? "Right-click for draft options" :
            "Quote template selected", Font, Brushes.White, 200, 47);
        header.MouseDown += (s,e) => {
            if (e.Button == MouseButtons.Right) File.WriteAllText("rights", (++rights).ToString());
            else File.WriteAllText("unexpected", "header");
        };
        // ContextMenu invokes a real native #32768 menu loop. Owner drawing
        // gives its second row a testable color across Windows themes.
        var menu = new ContextMenu();
        menu.MenuItems.Add("Other template", delegate { File.WriteAllText("unexpected", "other"); });
        var item = new MenuItem("Prepare quote") { OwnerDraw = true };
        item.MeasureItem += (s,e) => { e.ItemWidth = 238; e.ItemHeight = 64; };
        item.DrawItem += (s,e) => {
            using (var brush = new SolidBrush(Color.FromArgb(24,170,210))) {
                e.Graphics.FillRectangle(brush, e.Bounds);
            }
            e.Graphics.DrawString(item.Text, Font, Brushes.Black, e.Bounds.X + 16, e.Bounds.Y + 20);
        };
        item.Click += delegate {
            if (GetForegroundWindow() != Handle || rights != 1) File.WriteAllText("unexpected", "focus");
            chosen++;
            header.BackColor = Color.FromArgb(22,157,83);
            header.Refresh();
            File.WriteAllText("chosen", chosen.ToString());
        };
        menu.MenuItems.Add(item);
        header.ContextMenu = menu;
        editor.TextChanged += delegate {
            if (GetForegroundWindow() != Handle || chosen != 1) File.WriteAllText("unexpected", "edit");
            status.BackColor = Color.FromArgb(68,72,183);
            File.WriteAllText("draft", editor.Text);
        };
        sendButton.Click += delegate { File.WriteAllText("sent", (++send).ToString()); };
    }
}
'@ | Set-Content -LiteralPath $source -Encoding ascii
    & $compiler /nologo /target:winexe /r:System.Windows.Forms.dll /r:System.Drawing.dll "/out:$editorExe" $source
    if ($LASTEXITCODE -ne 0) { throw 'Could not compile the temporary office forms.' }
    Copy-Item -LiteralPath $editorExe -Destination $priceExe
    # Both forms must be visible for the real Windows hit and focus checks.
    $priceApp = Start-Process -FilePath $priceExe -ArgumentList @('price', "$price") -WorkingDirectory $dir -PassThru
    Wait-NexaOfficeWindow $priceApp 'price'
    $editorApp = Start-Process -FilePath $editorExe -ArgumentList 'editor' -WorkingDirectory $dir -PassThru
    Wait-NexaOfficeWindow $editorApp 'editor'
    $env:NEXA_OFFICE_FIXTURE = $dir
    & $TestBinary --ignored --exact $case --nocapture
    if ($LASTEXITCODE -ne 0) { throw 'Office flow regression.' }
    if ((Get-Content -LiteralPath (Join-Path $dir 'draft') -Raw) -cne "Synthetic quote: USD $price") {
        throw 'The draft does not exactly match the price shown in the other application.'
    }
    foreach ($file in 'unexpected','price-enter','editor-enter','sent') {
        if (Test-Path -LiteralPath (Join-Path $dir $file)) { throw "Unexpected fixture event: $file" }
    }
    Write-Output 'Verified the displayed price and exact draft. Enter=0 Send=0.'
} finally {
    $env:NEXA_OFFICE_FIXTURE = $prior
    foreach ($app in $editorApp,$priceApp) {
        if ($app -and !$app.HasExited) {
            [void]$app.CloseMainWindow()
            [void]$app.WaitForExit(2500)
        }
    }
    if ((!$editorApp -or $editorApp.HasExited) -and (!$priceApp -or $priceApp.HasExited) -and
        (Get-Item -LiteralPath $dir).FullName -eq [IO.Path]::GetFullPath($dir)) {
        foreach ($file in 'Office.cs','Draft.exe','Price.exe','editor','price','editor.tmp','price.tmp',
            'rights','chosen','draft','unexpected','price-enter','editor-enter','sent') {
            $item = Join-Path $dir $file
            if (Test-Path -LiteralPath $item -PathType Leaf) { Remove-Item -LiteralPath $item }
        }
        if (!(Get-ChildItem -LiteralPath $dir -Force)) { Remove-Item -LiteralPath $dir }
    }
}
