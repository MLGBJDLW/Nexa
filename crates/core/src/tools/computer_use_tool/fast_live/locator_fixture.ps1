# In-memory dashboard. The optional accessibility probe uses only its own
# non-activating offscreen WPF hosts. No desktop capture, URL or input.
$ErrorActionPreference='Stop'
Add-Type -AssemblyName PresentationCore, PresentationFramework, WindowsBase
$scene = [System.Windows.Media.DrawingVisual]::new()
$graphics = $scene.RenderOpen()
$graphics.DrawRectangle([System.Windows.Media.Brushes]::White, $null, [System.Windows.Rect]::new(0,0,1024,640))
$graphics.DrawRectangle([System.Windows.Media.Brushes]::AliceBlue, $null, [System.Windows.Rect]::new(0,0,220,640))
$graphics.DrawRectangle([System.Windows.Media.Brushes]::WhiteSmoke, $null, [System.Windows.Rect]::new(0,0,1024,50))
function Draw-FixtureLabel([string]$text, [double]$x, [double]$y, [double]$size) {
    $layout=[System.Windows.Media.FormattedText]::new($text,[Globalization.CultureInfo]::GetCultureInfo('en-US'),
        [System.Windows.FlowDirection]::LeftToRight, [System.Windows.Media.Typeface]::new('Segoe UI'),
        $size, [System.Windows.Media.Brushes]::MidnightBlue, 1.0)
    $graphics.DrawText($layout,[System.Windows.Point]::new($x,$y))
}
Draw-FixtureLabel 'Overview    |    Usage    |    Token Plan    |    Help' 36 12 17
Draw-FixtureLabel 'Dashboard' 29 92 22
Draw-FixtureLabel 'Settings' 29 150 22
Draw-FixtureLabel 'Billing' 29 208 22
Draw-FixtureLabel 'Token Plan' 280 90 35
Draw-FixtureLabel 'Remaining' 280 190 28
Draw-FixtureLabel '8,740.25 credits' 280 237 39
Draw-FixtureLabel 'Total granted' 655 190 28
Draw-FixtureLabel '10,000 credits' 655 237 39
Draw-FixtureLabel 'Sample dashboard, no account data' 280 367 19
Draw-FixtureLabel 'Password  secret' 280 492 21
$graphics.Close()
$bitmap=[System.Windows.Media.Imaging.RenderTargetBitmap]::new(1024,640,96,96,[System.Windows.Media.PixelFormats]::Pbgra32)
$bitmap.Render($scene)
$encoder=[System.Windows.Media.Imaging.PngBitmapEncoder]::new()
$encoder.Frames.Add([System.Windows.Media.Imaging.BitmapFrame]::Create($bitmap))
$file=[IO.File]::Create($env:NEXA_LOCATOR_FIXTURE)
try { $encoder.Save($file) } finally { $file.Dispose() }

if (!$env:NEXA_LOCATOR_HANDLES) { exit 0 }
$hosts = @()
foreach ($blank in @($false,$true)) {
    $params = [System.Windows.Interop.HwndSourceParameters]::new('Nexa local locator fixture', 1024, 640)
    $params.PositionX = -30000
    $params.PositionY = if ($blank) { -27000 } else { -30000 }
    $params.WindowStyle = -1879048192
    $params.ExtendedWindowStyle = 0x08000080
    $hostWindow = [System.Windows.Interop.HwndSource]::new($params)
    $panel = [System.Windows.Controls.Canvas]::new()
    $panel.Background = [System.Windows.Media.Brushes]::White
    if (!$blank) {
        $panel.Background = [System.Windows.Media.ImageBrush]::new($bitmap)
        $index = 0
        foreach ($caption in @('Overview','Usage','Token Plan','Help','Dashboard','Settings','Billing')) {
            $button = [System.Windows.Controls.Button]::new()
            $button.Content = $caption
            $button.Width = 120
            $button.Height = 28
            [System.Windows.Controls.Canvas]::SetLeft($button, 24)
            [System.Windows.Controls.Canvas]::SetTop($button, 15 + 34*$index)
            $panel.Children.Add($button) | Out-Null
            $index++
        }
    }
    $hostWindow.RootVisual = $panel
    $panel.UpdateLayout()
    $hosts += $hostWindow
}
$timer = [System.Windows.Threading.DispatcherTimer]::new()
$timer.Interval = [TimeSpan]::FromSeconds(25)
$timer.Add_Tick({ $timer.Stop(); foreach($h in $hosts){ $h.Dispose() }; [System.Windows.Threading.Dispatcher]::CurrentDispatcher.InvokeShutdown() })
$timer.Start()
[IO.File]::WriteAllText($env:NEXA_LOCATOR_HANDLES, (($hosts | ForEach-Object { $_.Handle.ToInt64() }) -join ','))
[System.Windows.Threading.Dispatcher]::Run()
