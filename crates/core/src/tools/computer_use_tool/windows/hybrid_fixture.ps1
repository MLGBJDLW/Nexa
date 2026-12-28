# A disposable offscreen provider. It never activates, handles keyboard/mouse
# input, opens a dialog or uses an existing desktop application's HWND.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName PresentationFramework, PresentationCore, WindowsBase
$folder = $env:NEXA_HYBRID_FIXTURE
if (-not $folder -or -not [IO.Directory]::Exists($folder)) { exit 2 }
$params = [System.Windows.Interop.HwndSourceParameters]::new('Nexa UIA fixture', 320, 240)
$params.PositionX = -30000
$params.PositionY = -30000
$params.WindowStyle = -1879048192 # WS_POPUP | WS_VISIBLE
$params.ExtendedWindowStyle = 0x08000080 # WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW
$hostWindow = [System.Windows.Interop.HwndSource]::new($params)
$panel = [System.Windows.Controls.StackPanel]::new()
$single = [System.Windows.Controls.ListBox]::new()
$multiple = [System.Windows.Controls.ListBox]::new()
$multiple.SelectionMode = 'Multiple'
foreach ($list in @($single, $multiple)) {
    $list.Height = 75
    $list.Items.Add('First') | Out-Null
    $list.Items.Add('Second') | Out-Null
    $list.SelectedIndex = 0
    $panel.Children.Add($list) | Out-Null
}
$single.Add_SelectionChanged({
    [IO.File]::AppendAllText((Join-Path $folder 'events'),"S$($single.SelectedIndex)")
})
$multiple.Add_SelectionChanged({
    [IO.File]::AppendAllText((Join-Path $folder 'events'),"M$($multiple.SelectedIndex)")
})
$button = [System.Windows.Controls.Button]::new()
$button.Height = 40
$label = [System.Windows.Controls.TextBlock]::new()
$label.Text = 'Caption'
$button.Content = $label
$button.Add_Click({ [IO.File]::AppendAllText((Join-Path $folder 'events'),'B') })
$panel.Children.Add($button) | Out-Null
$hostWindow.RootVisual = $panel
$panel.UpdateLayout()
$timer = [System.Windows.Threading.DispatcherTimer]::new()
$timer.Interval = [TimeSpan]::FromSeconds(20)
$timer.Add_Tick({ $timer.Stop(); $hostWindow.Dispose(); [System.Windows.Threading.Dispatcher]::CurrentDispatcher.InvokeShutdown() })
$timer.Start()
[IO.File]::WriteAllText((Join-Path $folder 'hwnd'), $hostWindow.Handle.ToInt64().ToString())
[System.Windows.Threading.Dispatcher]::Run()
