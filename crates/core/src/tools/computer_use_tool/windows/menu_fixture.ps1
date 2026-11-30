$inputCase = $env:NEXA_FIXTURE_INPUT -eq '1'
if ($env:NEXA_FIXTURE_WPF_MENU -eq '1') {
    Add-Type -AssemblyName PresentationFramework
    $other = [Windows.Window]::new()
    $other.Title = 'Nexa unrelated menu fixture'
    $other.Width = 250
    $other.Height = 100
    $other.Show()
    $form = [Windows.Window]::new()
    $form.Title = 'Nexa owned menu fixture'
    $form.WindowStartupLocation = 'CenterScreen'
    $form.Width = 420
    $form.Height = 230
    $panel = [Windows.Controls.StackPanel]::new()
    $tree = [Windows.Controls.TreeView]::new()
    $folder = [Windows.Controls.TreeViewItem]::new()
    $folder.Header = 'Folder'
    [void]$folder.Items.Add('Child')
    [void]$tree.Items.Add($folder)
    [void]$panel.Children.Add($tree)
    $button = [Windows.Controls.Button]::new()
    $button.Content = 'Open commands'
    [void]$panel.Children.Add($button)
    $form.Content = $panel
    $menu = [Windows.Controls.ContextMenu]::new()
    $apply = [Windows.Controls.MenuItem]::new()
    $apply.Header = 'Apply choice'
    $apply.Add_Click({ $form.Title = 'Nexa menu choice applied' })
    [void]$menu.Items.Add($apply)
    $menu.PlacementTarget = $button
    $menu.Placement = 'Right'
    if ($inputCase) {
        $form.Add_ContentRendered({ $form.Topmost = $true; [void]$form.Activate(); [void]$button.Focus(); $form.Topmost = $false })
        Add-Type -AssemblyName System.Windows.Controls.Ribbon
        $form.Width = 700
        $form.Height = 420
        $ribbon = [Windows.Controls.Ribbon.Ribbon]::new()
        $tab = [Windows.Controls.Ribbon.RibbonTab]::new()
        $tab.Header = 'Home'
        $tab.KeyTip = 'H'
        $group = [Windows.Controls.Ribbon.RibbonGroup]::new()
        $group.Header = 'Format'
        $bold = [Windows.Controls.Ribbon.RibbonButton]::new()
        $bold.Label = 'Bold'
        $bold.KeyTip = 'B'
        $bold.Add_Click({ $form.Title = 'Nexa KeyTips completed' })
        [void]$group.Items.Add($bold)
        [void]$tab.Items.Add($group)
        [void]$ribbon.Items.Add($tab)
        $panel.Children.Insert(0,$ribbon)
        $button.Add_PreviewMouseLeftButtonDown({
            $keys = [Windows.Input.Keyboard]::Modifiers
            $form.Title = "Nexa click $([int]$keys)"
        })
    } else {
        $button.Add_Click({ $menu.IsOpen = $true })
    }
    [void]$form.ShowDialog()
    $other.Close()
    return
}

Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
$dateCase = $env:NEXA_FIXTURE_DATE -eq '1'
if ($dateCase) { [Windows.Forms.Application]::EnableVisualStyles() }
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class FixtureMenu {
    [StructLayout(LayoutKind.Sequential)] struct Point { public int X, Y; }
    [DllImport("user32")] static extern IntPtr WindowFromPoint(Point point);
    [DllImport("user32")] static extern IntPtr GetAncestor(IntPtr hwnd, uint flag);
    [DllImport("user32")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32")] static extern bool GetCursorPos(out Point saved);
    [DllImport("user32")] static extern bool SetCursorPos(int x, int y);
    [DllImport("user32")] static extern void mouse_event(uint flags,uint x,uint y,uint data,UIntPtr extra);
    public static void ActivateFixture(IntPtr form, int x, int y) {
        Point target = new Point { X=x, Y=y }, saved;
        if (GetForegroundWindow()==form || GetAncestor(WindowFromPoint(target),2)!=form || !GetCursorPos(out saved)) return;
        if (SetCursorPos(x,y) && GetAncestor(WindowFromPoint(target),2)==form) {
            mouse_event(2,0,0,0,UIntPtr.Zero);
            mouse_event(4,0,0,0,UIntPtr.Zero);
        }
        SetCursorPos(saved.X,saved.Y);
    }
    [DllImport("user32")] public static extern bool SetProcessDPIAware();
    [DllImport("user32", CharSet=CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr hwnd, uint msg, IntPtr key, IntPtr data);
    [DllImport("user32")] public static extern IntPtr CreatePopupMenu();
    [DllImport("user32", CharSet=CharSet.Unicode)] public static extern bool AppendMenu(IntPtr menu, uint flags, UIntPtr id, string label);
    [DllImport("user32")] public static extern uint TrackPopupMenu(IntPtr menu, uint flags, int x, int y, int reserved, IntPtr window, IntPtr rect);
    [DllImport("user32")] public static extern bool DestroyMenu(IntPtr menu);

}
"@
[void][FixtureMenu]::SetProcessDPIAware()
$other = [Windows.Forms.Form]::new()
$other.Text = 'Nexa unrelated menu fixture'
$other.Show()
$form = [Windows.Forms.Form]::new()
$form.Text = 'Nexa owned menu fixture'
$form.StartPosition = 'CenterScreen'
$form.ClientSize = [Drawing.Size]::new(420,230)
$tree = [Windows.Forms.TreeView]::new()
$tree.SetBounds(15,15,190,190)
$node = $tree.Nodes.Add('Folder')
[void]$node.Nodes.Add('Child')
$button = [Windows.Forms.Button]::new()
$button.Text = 'Open commands'
$button.SetBounds(230,50,150,48)
$combo = [Windows.Forms.ComboBox]::new()
$combo.DropDownStyle = 'DropDownList'
$combo.AccessibleName = 'Layout'
$combo.SetBounds(230,205,160,22)
[void]$combo.Items.AddRange(@('Compact layout', 'Wide layout', 'Tall layout'))
$combo.SelectedIndex = 0
$combo.Add_SelectionChangeCommitted({ $form.Text = "Nexa selected $($combo.SelectedItem)" })
$form.Controls.AddRange(@($tree,$button,$combo))
if ($dateCase) {
    $picker = [Windows.Forms.DateTimePicker]::new()
    $picker.Format = 'Short'
    $picker.RightToLeft = 'No'
    $picker.SetBounds(220,125,160,24)
    $picker.Value = [datetime]::new(2026,11,15)
    $picker.Add_ValueChanged({ $form.Text = "Nexa selected $($picker.Value.ToString('yyyy-MM-dd', [Globalization.CultureInfo]::InvariantCulture))" })
    $form.Controls.Add($picker)
}
$openList = [Windows.Forms.Timer]::new()
$openList.Interval = 250
$openList.Add_Tick({
    $openList.Stop()
    if ($dateCase) {
        [void]$picker.Focus()
        # F4 on the fixture picker opens its real common-controls calendar.
        [void][FixtureMenu]::SendMessage($picker.Handle,0x100,[IntPtr]115,[IntPtr]1)
        [void][FixtureMenu]::SendMessage($picker.Handle,0x101,[IntPtr]115,[IntPtr]1)
    } else {
        [void]$combo.Focus()
        $combo.DroppedDown = $true
    }
})
$timer = [Windows.Forms.Timer]::new()
$timer.Interval = 50
if ($inputCase) {
    $strip = [Windows.Forms.MenuStrip]::new()
    $homeMenu = [Windows.Forms.ToolStripMenuItem]::new('&Home')
    $bold = $homeMenu.DropDownItems.Add('&Bold')
    $bold.Add_Click({ $form.Text = 'Nexa KeyTips completed' })
    [void]$strip.Items.Add($homeMenu)
    $form.MainMenuStrip = $strip
    $form.Controls.Add($strip)
    $button.Add_MouseDown({
        $keys = [Windows.Forms.Control]::ModifierKeys
        $mask = 0
        if ($keys.HasFlag([Windows.Forms.Keys]::Alt)) { $mask += 1 }
        if ($keys.HasFlag([Windows.Forms.Keys]::Control)) { $mask += 2 }
        if ($keys.HasFlag([Windows.Forms.Keys]::Shift)) { $mask += 4 }
        $form.Text = "Nexa click $mask"
    })
} else {
    $button.Add_Click({ $timer.Start() })
}
$timer.Add_Tick({
    $timer.Stop()
    $menu = [FixtureMenu]::CreatePopupMenu()
    try {
        [void][FixtureMenu]::AppendMenu($menu,0,[UIntPtr]::new([uint32]101),'Keep editing')
        [void][FixtureMenu]::AppendMenu($menu,0,[UIntPtr]::new([uint32]102),'Apply choice')
        $point = $form.PointToScreen([Drawing.Point]::new($form.ClientSize.Width-3,90))
        $choice = [FixtureMenu]::TrackPopupMenu($menu,256,$point.X,$point.Y,0,$form.Handle,[IntPtr]::Zero)
        if ($choice -eq 102) { $form.Text = 'Nexa menu choice applied' }
    } finally { [void][FixtureMenu]::DestroyMenu($menu) }
})
$form.Add_Shown({
    $form.Activate()
    if ($env:NEXA_FIXTURE_COMBO -eq '1' -or $dateCase -or $inputCase) {
        $form.TopMost = $true
        $form.Activate()
        if (!$inputCase) {
            $point = $form.PointToScreen([Drawing.Point]::new(30,220))
            [FixtureMenu]::ActivateFixture($form.Handle,$point.X,$point.Y)
        }
        $form.TopMost = $false
        if (!$inputCase) { $openList.Start() } else { [void]$button.Focus() }
    }
})
[Windows.Forms.Application]::Run($form)
$other.Dispose()
