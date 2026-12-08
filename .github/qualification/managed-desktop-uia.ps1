param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Evidence
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not $env:STACKRINSE_STAGE11_BOUND_VOLUME -or -not $env:STACKRINSE_VHD_FIXTURE_ROOT) {
    throw 'This UI probe requires the bound disposable hosted VHD.'
}

# Use Windows UI Automation with the actual optimized application's renderer.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
$descendants = [System.Windows.Automation.TreeScope]::Descendants
$nameProperty = [System.Windows.Automation.AutomationElement]::NameProperty
$readEvidence = "$PSScriptRoot/managed-desktop-evidence.py"

function Wait-Ready([scriptblock]$Probe, [string]$Description, [int]$Seconds = 20) {
    $deadline = [DateTime]::UtcNow.AddSeconds($Seconds)
    do {
        $value = & $Probe
        if ($value) { return $value }
        Start-Sleep -Milliseconds 200
    } while ([DateTime]::UtcNow -lt $deadline)
    throw $Description
}

function Find-Control([string]$Name, $Type) {
    $condition = [System.Windows.Automation.PropertyCondition]::new($nameProperty, $Name)
    $window.FindAll($descendants, $condition) | Where-Object {
        $_.Current.IsEnabled -and $_.Current.ControlType -eq $Type
    } | Select-Object -First 1
}

function Click([string]$Name) {
    $button = Wait-Ready { Find-Control $Name ([System.Windows.Automation.ControlType]::Button) } "Missing enabled '$Name' button."
    $button.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
}

function Select-Sample([int]$Number) {
    $dot = [char]0x00B7
    $name = "Sample $Number $dot fixture.cpython-312.pyc"
    $checkbox = Wait-Ready {
        $exact = Find-Control $name ([System.Windows.Automation.ControlType]::CheckBox)
        if ($exact) { return $exact }
        $window.FindAll($descendants, [System.Windows.Automation.Condition]::TrueCondition) |
            Where-Object {
                $_.Current.IsEnabled -and $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::CheckBox -and
                $_.Current.Name -like "Sample $Number *"
            } | Select-Object -First 1
    } "Sample $Number was unavailable for selection."
    $checkbox.GetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern).Toggle()
}

function Wait-Records([string]$First, [string]$Second) {
    Wait-Ready {
        $result = & $env:STACKRINSE_STAGE10_PYTHON -I -S $readEvidence $env:STACKRINSE_VHD_FIXTURE_ROOT probe $First $Second
        $result -eq 'observed'
    } "The native fixture journals did not confirm '$First' and '$Second'." 25 | Out-Null
}

function Wait-RenderedOutcome {
    Wait-Ready {
        $window.FindAll($descendants, [System.Windows.Automation.Condition]::TrueCondition) |
            Where-Object { $_.Current.Name -like 'Operation ended*' } | Select-Object -First 1
    } 'The workbench did not render the completed operation.' | Out-Null
}

function Capture([string]$Name) {
    $bounds = $window.Current.BoundingRectangle
    if ($bounds.Width -le 0 -or $bounds.Height -le 0) { throw 'The native window has no visible capture area.' }
    $bitmap = [System.Drawing.Bitmap]::new([int]$bounds.Width, [int]$bounds.Height)
    try {
        $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
        try {
            $graphics.CopyFromScreen([int]$bounds.X, [int]$bounds.Y, 0, 0, $bitmap.Size)
            $bitmap.Save((Join-Path $evidence "$Name.png"), [System.Drawing.Imaging.ImageFormat]::Png)
        } finally { $graphics.Dispose() }
    } finally { $bitmap.Dispose() }
}

function Invoke-Workbench([string]$Phase) {
    $profile = Join-Path $env:RUNNER_TEMP ('stackrinse-stage11-webview-' + [Guid]::NewGuid().ToString('N'))
    $env:WEBVIEW2_USER_DATA_FOLDER = $profile
    $process = Start-Process -FilePath $Executable -PassThru
    $window = $null
    try {
        $window = Wait-Ready {
            $process.Refresh()
            if ($process.HasExited) { throw "Managed qualification process exited with $($process.ExitCode)." }
            if ($process.MainWindowHandle -eq [IntPtr]::Zero -or $process.MainWindowTitle -ne 'StackRinse' -or -not $process.Responding) {
                return
            }
            $candidate = [System.Windows.Automation.AutomationElement]::FromHandle($process.MainWindowHandle)
            $bounds = $candidate.Current.BoundingRectangle
            if ($bounds.Width -lt 320 -or $bounds.Height -lt 240) { return }
            $webview = Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'" |
                Where-Object { $_.CommandLine -and $_.CommandLine.IndexOf($profile, [StringComparison]::OrdinalIgnoreCase) -ge 0 } |
                Select-Object -First 1
            if ($webview) { $candidate }
        } 'The optimized Windows application did not create its interactive window and isolated WebView2 process.' 30
        $pattern = $null
        if ($window.TryGetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern, [ref]$pattern) -and $pattern.Current.CanMaximize) {
            $pattern.SetWindowVisualState([System.Windows.Automation.WindowVisualState]::Maximized)
        }
        Click 'Open registered workspace'
        switch ($Phase) {
            'quarantine' {
                Click 'Scan managed artifacts'
                Select-Sample 1
                Select-Sample 2
                Click 'Review quarantine'
                Wait-Ready { Find-Control 'Confirm quarantine' ([System.Windows.Automation.ControlType]::Button) } 'No immutable quarantine review appeared.' | Out-Null
                Capture '01-cleanup-review'
                Click 'Confirm quarantine'
                Wait-Records 'quarantined' 'quarantined'
                Wait-RenderedOutcome
                Click 'Recovery Center'
                Start-Sleep -Milliseconds 500
                Capture '02-quarantined'
            }
            'recover' {
                Wait-Records 'quarantined' 'quarantined'
                Click 'Recovery Center'
                Select-Sample 1
                Click 'Review restore'
                Wait-Ready { Find-Control 'Confirm restore' ([System.Windows.Automation.ControlType]::Button) } 'No restoration review appeared.' | Out-Null
                Capture '03-restore-review'
                Click 'Confirm restore'
                Wait-Records 'restored' 'quarantined'
                Select-Sample 2
                Click 'Review permanently remove'
                Wait-Ready { Find-Control 'Confirm permanently remove' ([System.Windows.Automation.ControlType]::Button) } 'No irreversible review appeared.' | Out-Null
                Capture '04-removal-review'
                Click 'Confirm permanently remove'
                Wait-Records 'restored' 'removed'
                Wait-RenderedOutcome
                Start-Sleep -Milliseconds 500
                Capture '05-recovery-outcomes'
            }
            'verify' {
                Wait-Records 'restored' 'removed'
                Click 'Recovery Center'
                Click 'Light theme'
                Wait-Ready {
                    (Find-Control 'Restored' ([System.Windows.Automation.ControlType]::Text)) -and
                    (Find-Control 'Permanently removed' ([System.Windows.Automation.ControlType]::Text))
                } 'The reopened workbench did not render both persisted outcomes.' | Out-Null
                Start-Sleep -Milliseconds 500
                Capture '06-restart-light'
            }
            default { throw 'Unknown native qualification phase.' }
        }
        Write-Host "Windows UI Automation completed the managed phase '$Phase'."
    } catch {
        if ($window) {
            try { Capture "failure-$Phase" } catch { Write-Warning "Native screenshot unavailable: $_" }
            $window.FindAll($descendants, [System.Windows.Automation.Condition]::TrueCondition) |
                Where-Object { $_.Current.Name } | Select-Object -First 32 |
                ForEach-Object { Write-Host "$($_.Current.ControlType.ProgrammaticName) $($_.Current.Name)" }
        }
        throw
    } finally {
        if (-not $process.HasExited) { $process.Kill() }
        if (-not $process.WaitForExit(10000)) { throw 'Qualification desktop did not exit.' }
    }
}

Invoke-Workbench 'quarantine'
Remove-Item Env:STACKRINSE_STAGE11_INITIALIZE
Invoke-Workbench 'recover'
Invoke-Workbench 'verify'
& $env:STACKRINSE_STAGE10_PYTHON -I -S $readEvidence $env:STACKRINSE_VHD_FIXTURE_ROOT verify $evidence
if ($LASTEXITCODE -ne 0) { throw 'The persisted native journal or measured free-space evidence could not be verified.' }
