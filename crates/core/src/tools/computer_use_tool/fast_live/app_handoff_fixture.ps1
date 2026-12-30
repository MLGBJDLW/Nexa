# Windows PowerShell 5.1 -NoProfile -NonInteractive -STA -Command <UTF-8 script contents>
# NEXA_APP_FIXTURE is the output directory. NEXA_APP_DUPLICATE=1 adds a fourth tab.
# The stream is UTF-8 JSONL, one response and one 1280x720 PNG per command.
$ErrorActionPreference = 'Stop'
$encoding = [System.Text.UTF8Encoding]::new($false)
[Console]::InputEncoding = $encoding
[Console]::OutputEncoding = $encoding
if ([string]::IsNullOrWhiteSpace($env:NEXA_APP_FIXTURE)) { throw 'Missing NEXA_APP_FIXTURE' }
$output = [IO.Directory]::CreateDirectory($env:NEXA_APP_FIXTURE).FullName
Add-Type -AssemblyName PresentationFramework, PresentationCore, WindowsBase

# A detached WPF tree reports IsVisible=false and refuses InputHitTest.
# Supply only a visual root. No HWND, composition surface, desktop capture,
# automation peer, input device, keyboard focus or system event is involved.
Add-Type -ReferencedAssemblies WindowsBase,PresentationCore,PresentationFramework,System.Xaml -TypeDefinition @"
using System.Windows;
using System.Windows.Media;
public sealed class FixtureVisualSource : PresentationSource {
    private Visual root;
    public override Visual RootVisual {
        get { return root; }
        set { var old = root; root = value; RootChanged(old, value); }
    }
    public override bool IsDisposed { get { return false; } }
    protected override CompositionTarget GetCompositionTargetCore() { return null; }
}
"@

$root = [System.Windows.Markup.XamlReader]::Parse(@"
<DockPanel xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation"
           TextElement.FontFamily="Microsoft YaHei UI" TextElement.Foreground="#20374E"
           TextOptions.TextFormattingMode="Display" Background="#F0F4F8">
  <Grid DockPanel.Dock="Top" Height="78" Background="#14374D">
    <TextBlock Text="项目工作区" HorizontalAlignment="Left" VerticalAlignment="Center"
               Margin="44,0" FontSize="25" FontWeight="SemiBold" Foreground="White"/>
    <TextBlock Text="离线演示　·　全部为模拟数据" HorizontalAlignment="Right" VerticalAlignment="Center"
               Margin="44,0" FontSize="17" Foreground="#BDE8DC"/>
  </Grid>
  <TabControl Name="ProjectTabs" Margin="44,40,44,44" Padding="0" Background="White"
              BorderBrush="#B3C4D3" FontSize="21">
    <TabControl.Resources>
      <Style TargetType="TabItem">
        <Setter Property="Width" Value="220"/>
        <Setter Property="Height" Value="62"/>
        <Setter Property="Foreground" Value="#30475F"/>
        <Setter Property="Background" Value="#E3ECF4"/>
        <Style.Triggers>
          <Trigger Property="IsSelected" Value="True">
            <Setter Property="Foreground" Value="#00625A"/>
            <Setter Property="FontWeight" Value="SemiBold"/>
            <Setter Property="Background" Value="White"/>
          </Trigger>
        </Style.Triggers>
      </Style>
    </TabControl.Resources>
    <TabItem Header="项目首页"/>
    <TabItem Header="项目记录"/>
    <TabItem Header="系统设置"/>
  </TabControl>
</DockPanel>
"@)
$tabs = $root.FindName('ProjectTabs')
$duplicate = $env:NEXA_APP_DUPLICATE -eq '1'
if ($duplicate) {
    $other = [System.Windows.Controls.TabItem]::new()
    $other.Header = $tabs.Items[1].Header
    [void]$tabs.Items.Add($other)
}
foreach ($tab in $tabs.Items) {
    $body = [System.Windows.Markup.XamlReader]::Parse(@"
<StackPanel xmlns="http://schemas.microsoft.com/winfx/2006/xaml/presentation" Margin="48,42">
  <TextBlock Name="Heading" FontSize="32" FontWeight="SemiBold"/>
  <TextBlock Text="示例项目　/　设计评审" FontSize="18" Foreground="#536A7B" Margin="0,14,0,34"/>
  <Border Background="#F1F6F8" Padding="28,26" CornerRadius="8">
    <StackPanel>
      <TextBlock Text="常用操作" FontSize="19" FontWeight="SemiBold"/>
      <Button Name="Shortcut" Content="项目记录" HorizontalAlignment="Left" Margin="0,18,0,12"
              Padding="28,12" FontSize="19" Background="#E1F0ED" Foreground="#115852" BorderBrush="#A1C7C0"/>
      <TextBlock Name="Note" Text="查看示例项目的工作摘要" FontSize="17" Foreground="#536A7B"/>
    </StackPanel>
  </Border>
</StackPanel>
"@)
    $body.FindName('Heading').Text = $tab.Header
    $button = $body.FindName('Shortcut')
    $button.Tag = $body.FindName('Note')
    $button.Add_Click({
        param($sender, $eventArgs)
        $sender.Tag.Text = '工作摘要　·　今日新增两条记录'
    })
    $tab.Content = $body
}
$tabs.SelectedIndex = 0
$size = [System.Windows.Size]::new(1280, 720)
$rect = [System.Windows.Rect]::new($size)
$source = [FixtureVisualSource]::new()
$source.RootVisual = $root

function Update-FixtureLayout {
    $root.Measure($size)
    $root.Arrange($rect)
    $root.UpdateLayout()
}

function Find-FixtureControl([System.Windows.Point]$point) {
    $node = $root.InputHitTest($point)
    while ($null -ne $node) {
        if ($node -is [System.Windows.Controls.TabItem] -or $node -is [System.Windows.Controls.Button]) {
            if ($node.IsEnabled -and $node.IsVisible) { return $node }
            return
        }
        $node = [System.Windows.Media.VisualTreeHelper]::GetParent($node)
    }
}

function Get-FixtureControls([System.Windows.DependencyObject]$visual) {
    if ($visual -is [System.Windows.Controls.TabItem] -or $visual -is [System.Windows.Controls.Button]) {
        $point = $visual.TranslatePoint([System.Windows.Point]::new($visual.ActualWidth / 2, $visual.ActualHeight / 2), $root)
        if ([object]::ReferenceEquals($visual, (Find-FixtureControl $point))) {
            $item = [ordered]@{
                role = 'button'
                name = ''
                x = [int][Math]::Round(1000 * $point.X / $size.Width)
                y = [int][Math]::Round(1000 * $point.Y / $size.Height)
            }
            if ($visual -is [System.Windows.Controls.TabItem]) {
                $item.role = 'tab_item'
                $item.name = [string]$visual.Header
                if ($visual.IsSelected) { $item.selected = $true }
            } else {
                $item.name = [string]$visual.Content
            }
            $item
        }
    }
    $length = [System.Windows.Media.VisualTreeHelper]::GetChildrenCount($visual)
    for ($i = 0; $i -lt $length; $i++) {
        Get-FixtureControls ([System.Windows.Media.VisualTreeHelper]::GetChild($visual, $i))
    }
}

function Save-FixtureFrame([int]$number) {
    $bitmap = [System.Windows.Media.Imaging.RenderTargetBitmap]::new(1280, 720, 96, 96, [System.Windows.Media.PixelFormats]::Pbgra32)
    $bitmap.Render($root)
    $encoder = [System.Windows.Media.Imaging.PngBitmapEncoder]::new()
    $encoder.Frames.Add([System.Windows.Media.Imaging.BitmapFrame]::Create($bitmap))
    $file = [IO.File]::Create([IO.Path]::Combine($output, "$number.png"))
    try {
        $encoder.Save($file)
        $file.Position = 0
        return [Convert]::ToBase64String($digest.ComputeHash($file))
    } finally { $file.Dispose() }
}

$digest = [System.Security.Cryptography.SHA256]::Create()
$counts = [ordered]@{ clicks=0; typed=0; reused=0; submits=0; webSubmits=0; siteSubmits=0; observations=0; looks=0 }
$id = 0
$last = $null
$stage = if ($duplicate) { 'ambiguous' } else { 'tabs' }
try {
    Update-FixtureLayout
    while ($null -ne ($line = [Console]::ReadLine())) {
        $problem = $null
        try { $command = ConvertFrom-Json -InputObject $line } catch { $command = $null }
        switch -CaseSensitive ($command.action) {
            'observe' { $counts.observations++ }
            'look' { $counts.looks++ }
            'click' {
                if ($command.x -isnot [ValueType] -or $command.y -isnot [ValueType] -or
                    $command.x -is [bool] -or $command.y -is [bool] -or
                    $command.x -lt 0 -or $command.x -gt 1000 -or $command.y -lt 0 -or $command.y -gt 1000) {
                    $problem = 'invalid_command'
                    break
                }
                $counts.clicks++
                $point = [System.Windows.Point]::new($command.x * $size.Width / 1000, $command.y * $size.Height / 1000)
                $hit = Find-FixtureControl $point
                if ($hit -is [System.Windows.Controls.TabItem]) {
                    $hit.IsSelected = $true
                } elseif ($hit -is [System.Windows.Controls.Button]) {
                    $hit.RaiseEvent([System.Windows.RoutedEventArgs]::new([System.Windows.Controls.Button]::ClickEvent, $hit))
                }
            }
            default { $problem = 'invalid_command' }
        }
        Update-FixtureLayout
        $id++
        $image = Save-FixtureFrame $id
        # WPF paints the selected tab last. Return the visual order rather
        # than the paint order so selecting a tab cannot reorder its peers.
        $elements = @(Get-FixtureControls $root | Sort-Object @{Expression={ $_.role -eq 'button' }}, @{Expression={ $_.x }})
        $reply = [ordered]@{
            id = $id; stage = $stage; elements = $elements
            focused = $false; searchInput = $null; submitted = $false
            changed = ($null -ne $last -and $last -cne $image)
            counts = $counts; selectedIndex = $tabs.SelectedIndex
        }
        if ($problem) { $reply.error = $problem }
        $last = $image
        [Console]::WriteLine((ConvertTo-Json -InputObject $reply -Compress -Depth 5))
    }
} finally {
    $source.RootVisual = $null
    $digest.Dispose()
}
