param([long]$Handle, [string]$Screenshot, [switch]$Maximize, [string]$RecoveryState)

$ErrorActionPreference = 'Stop'
try {
    Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
    $window = [System.Windows.Automation.AutomationElement]::FromHandle([IntPtr]$Handle)
} catch {
    Write-Warning "Windows UI Automation could not attach to this desktop: $_"
    exit 2
}

if ($Maximize) {
    try {
        $pattern = $window.GetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern)
        if ($pattern.Current.CanMaximize) {
            $pattern.SetWindowVisualState([System.Windows.Automation.WindowVisualState]::Maximized)
        }
    } catch {
        Write-Warning 'Window maximization was unavailable. Continuing the UI Automation probe.'
    }
}

function Find-Control([string]$Name) {
    $condition = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::NameProperty, $Name)
    $window.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)
}

try {
    $deadline = [DateTime]::UtcNow.AddSeconds(12)
    do {
        $action = Find-Control 'New scan'
        if ($action -and $action.Current.IsEnabled) { break }
        Start-Sleep -Milliseconds 250
    } while ([DateTime]::UtcNow -lt $deadline)
    if (-not $action) {
        Write-Warning 'The runner did not expose WebView2 renderer controls to UI Automation.'
        exit 2
    }
} catch {
    Write-Warning "Windows UI Automation could not read the renderer control: $_"
    exit 2
}
if (-not $action.Current.IsEnabled) { throw 'New scan stayed disabled after settings initialization.' }

if ($RecoveryState) {
    $nav = Find-Control 'Recovery Center'
    if (-not $nav) { throw 'Recovery Center navigation was not exposed.' }
    $nav.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
    $separator = [char]0x00B7
    $recordName = "fixture.cpython-312.pyc $separator $RecoveryState"
    $deadline = [DateTime]::UtcNow.AddSeconds(10)
    do {
        $record = Find-Control $recordName
        if (-not $record) {
            $record = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants,
                [System.Windows.Automation.Condition]::TrueCondition) | Where-Object {
                ([string]$_.Current.Name).StartsWith("$recordName ", [StringComparison]::Ordinal)
            } | Select-Object -First 1
        }
        if ($record) { break }
        Start-Sleep -Milliseconds 250
    } while ([DateTime]::UtcNow -lt $deadline)
    if (-not $record) { throw 'The native workbench did not render the genuine NTFS outcome.' }
    if ($record.Current.ControlType -eq [System.Windows.Automation.ControlType]::Text) {
        $record = [System.Windows.Automation.TreeWalker]::ControlViewWalker.GetParent($record)
    }
    $pattern = $null
    if ($record.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$pattern)) {
        $pattern.Expand()
    } elseif ($record.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
        $pattern.Invoke()
    } else {
        Add-Type -AssemblyName System.Windows.Forms
        $record.SetFocus()
        [Windows.Forms.SendKeys]::SendWait('{ENTER}')
    }
    $deadline = [DateTime]::UtcNow.AddSeconds(5)
    do {
        $steps = Find-Control 'Recorded operation steps'
        if ($steps) { break }
        Start-Sleep -Milliseconds 250
    } while ([DateTime]::UtcNow -lt $deadline)
    if (-not $steps) { throw 'The recorded operation steps were not exposed after opening the record.' }
    Write-Host "Windows UI Automation read a genuine recovery record with state '$RecoveryState'."
} else {
    $modes = @('Scan Folders', 'Scan Drives', 'Scan All Drives', 'Saved Workspaces')
    $missing = $modes
    for ($attempt = 0; $attempt -lt 2 -and $missing; $attempt++) {
        $action = Find-Control 'New scan'
        if ($action -and $action.Current.IsEnabled -and
            $action.Current.ControlType -eq [System.Windows.Automation.ControlType]::Button) {
            try {
                $invoke = $action.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
                $invoke.Invoke()
            } catch {
                Write-Warning "Windows UI Automation could not invoke the renderer control: $_"
                exit 2
            }
        }
        $deadline = [DateTime]::UtcNow.AddSeconds(8)
        do {
            $missing = $modes | Where-Object { -not (Find-Control $_) }
            if (-not $missing) { break }
            Start-Sleep -Milliseconds 300
        } while ([DateTime]::UtcNow -lt $deadline)
    }
    if ($missing) { throw "Missing scan mode controls: $($missing -join ', ')" }
    Write-Host 'Windows UI Automation opened New scan and verified all four modes.'
}

try {
    $bounds = $window.Current.BoundingRectangle
    if ($bounds.Width -gt 0 -and $bounds.Height -gt 0) {
        $bitmap = [System.Drawing.Bitmap]::new([int]$bounds.Width, [int]$bounds.Height)
        try {
            $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
            try {
                $graphics.CopyFromScreen([int]$bounds.X, [int]$bounds.Y, 0, 0, $bitmap.Size)
                $bitmap.Save($Screenshot, [System.Drawing.Imaging.ImageFormat]::Png)
            } finally { $graphics.Dispose() }
        } finally { $bitmap.Dispose() }
    }
} catch {
    Write-Warning "Windows UI Automation verified the renderer controls. The runner could not capture the window: $_"
}
