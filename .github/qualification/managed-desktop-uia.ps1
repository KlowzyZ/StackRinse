param(
    [Parameter(Mandatory)][string]$Executable,
    [Parameter(Mandatory)][string]$Evidence,
    [switch]$Shell,
    [ValidateSet('restore','remove','deny-delete')][string]$Operation = 'restore'
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not $env:STACKRINSE_STAGE11_BOUND_VOLUME -or -not $env:STACKRINSE_VHD_FIXTURE_ROOT) {
    throw 'This UI probe requires the bound disposable hosted VHD.'
}

# Use Windows UI Automation with the actual optimized application's renderer.
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Drawing
if ($Shell) { . "$PSScriptRoot/managed-token.ps1" }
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

function Invoke-Control($button, [string]$Name, $owner = $window) {
    Write-Host "Activate '$Name'."
    if ($Shell) {
        $button.SetFocus()
        $point = [System.Windows.Point]::new(0.0, 0.0)
        if ($button.TryGetClickablePoint([ref]$point) -and
            [StackRinseQualificationToken]::Click([IntPtr]$owner.Current.NativeWindowHandle, [int]$point.X, [int]$point.Y)) {
            return
        }
    }
    $pattern = $null
    if ($button.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
        $pattern.Invoke()
    } elseif ($Shell -and $button.Current.IsKeyboardFocusable) {
        Add-Type -AssemblyName System.Windows.Forms
        $button.SetFocus()
        [Windows.Forms.SendKeys]::SendWait('{ENTER}')
    } else { throw "'$Name' does not expose an invocation pattern." }
}

function Click([string]$Name) {
    $button = Wait-Ready { Find-Control $Name ([System.Windows.Automation.ControlType]::Button) } "Missing enabled '$Name' button."
    Invoke-Control $button $Name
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
    $states = @($First)
    if ($Second) { $states += $Second }
    Wait-Ready {
        $result = & $env:STACKRINSE_STAGE10_PYTHON -I -S $readEvidence $env:STACKRINSE_VHD_FIXTURE_ROOT probe @states
        $result -eq 'observed'
    } "The native fixture journals did not confirm '$First' and '$Second'." 25 | Out-Null
}

function Select-Folder([int]$ProcessId) {
    Click 'Add folders'
    $title = 'Choose StackRinse scan folders'
    $dialog = Wait-Ready {
        $condition = [System.Windows.Automation.PropertyCondition]::new($nameProperty, $title)
        [System.Windows.Automation.AutomationElement]::RootElement.FindAll(
            [System.Windows.Automation.TreeScope]::Children, $condition) |
            Where-Object { $_.Current.ProcessId -eq $ProcessId } | Select-Object -First 1
    } 'The native folder picker did not open.'
    $keys = New-Object -ComObject WScript.Shell
    if (-not [StackRinseQualificationToken]::Focus([IntPtr]$dialog.Current.NativeWindowHandle)) { throw 'Could not focus the resolved native folder picker.' }
    $folder = Join-Path $env:STACKRINSE_VHD_FIXTURE_ROOT 'stage12-projects\sample-a'
    if ($folder -notmatch '^[A-Z]:\\stage12-projects\\sample-a$') { throw 'Unexpected fixture picker path.' }
    $keys.SendKeys('%d')
    Start-Sleep -Milliseconds 250
    $keys.SendKeys($folder + '{ENTER}')
    $select = Wait-Ready {
        $condition = [System.Windows.Automation.PropertyCondition]::new($nameProperty, 'Select Folder')
        $dialog.FindAll($descendants, $condition) | Where-Object {
            $_.Current.BoundingRectangle.Width -gt 0 -and $_.Current.BoundingRectangle.Height -gt 0
        } | Select-Object -First 1
    } 'The picker select button is unavailable.'
    # IFileDialog may expose the split button as text or without InvokePattern.
    $bounds = $select.Current.BoundingRectangle
    if (-not [StackRinseQualificationToken]::Click([IntPtr]$dialog.Current.NativeWindowHandle,
        [int]($bounds.Left + $bounds.Width / 2), [int]($bounds.Top + $bounds.Height / 2))) {
        throw 'The native picker lost focus before confirming the selected folder.'
    }
}

function Wait-RenderedOutcome {
    Wait-Ready {
        $window.FindAll($descendants, [System.Windows.Automation.Condition]::TrueCondition) |
            Where-Object { $_.Current.Name -like 'Operation ended*' } | Select-Object -First 1
    } 'The workbench did not render the completed operation.' | Out-Null
}

function Set-FixtureDeleteDenial {
    $vault = Join-Path $env:STACKRINSE_VHD_FIXTURE_ROOT 'stackrinse-stage13\.stackrinse-quarantine\sample-a'
    if ($vault -notmatch '^[A-Z]:\\stackrinse-stage13\\\.stackrinse-quarantine\\sample-a$') {
        throw 'Unexpected disposable vault path.'
    }
    $volume = Get-Volume -DriveLetter ($vault.Substring(0, 1))
    if ($volume.Path -ne $env:STACKRINSE_STAGE11_BOUND_VOLUME -or
        $volume.FileSystem -ne 'NTFS' -or $volume.FileSystemLabel -ne 'StackRinse fixture') {
        throw 'The disposable drive no longer matches the qualification binding.'
    }
    $file = Join-Path $vault 'artifact.stackrinse-held'
    if (-not (Test-Path -LiteralPath $file -PathType Leaf) -or -not (Test-Path -LiteralPath $vault -PathType Container)) { throw 'No verified disposable artifact is available.' }
    $sid = [Security.Principal.WindowsIdentity]::GetCurrent().User
    foreach ($entry in @(@{Path=$file; Right='Delete'}, @{Path=$vault; Right='DeleteSubdirectoriesAndFiles'})) {
        $acl = Get-Acl -LiteralPath $entry.Path
        $right = [Security.AccessControl.FileSystemRights] $entry.Right
        $deny = [Security.AccessControl.FileSystemAccessRule]::new($sid, $right, [Security.AccessControl.AccessControlType]::Deny)
        $acl.AddAccessRule($deny)
        Set-Acl -LiteralPath $entry.Path -AclObject $acl
        $after = Get-Acl -LiteralPath $entry.Path
        if (-not ($after.GetAccessRules($true, $false, [Security.Principal.SecurityIdentifier]) | Where-Object {
            $_.IdentityReference -eq $sid -and $_.AccessControlType -eq 'Deny' -and (($_.FileSystemRights -band $right) -eq $right)
        })) { throw 'The disposable delete denial did not persist.' }
    }
    'Verified a DELETE deny on the file and DELETE_CHILD deny on its vault directory for the actual test SID.' | Set-Content (Join-Path $evidence 'permission-test.txt')
}

function Wait-RemovalReview {
    Wait-Ready {
        $ready = Find-Control 'Review permanent removal' ([System.Windows.Automation.ControlType]::Button)
        if ($ready) { return $ready }
        Click 'Refresh managed records'
        Start-Sleep -Milliseconds 700
    } 'Removal did not become eligible after the persisted waiting period.' 45 | Out-Null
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
        if ($Shell) {
            [StackRinseQualificationToken]::Inspect($process.Id) | ConvertTo-Json | Set-Content "$evidence/$Phase-token.json"
        }
        $pattern = $null
        if ($window.TryGetCurrentPattern([System.Windows.Automation.WindowPattern]::Pattern, [ref]$pattern) -and $pattern.Current.CanMaximize) {
            $pattern.SetWindowVisualState([System.Windows.Automation.WindowVisualState]::Maximized)
        }
        if (-not $Shell) { Click 'Open registered workspace' }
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
            'shell-quarantine' {
                Click 'New scan'
                Select-Folder $process.Id
                Click 'Start scan'
                Click 'Projects'
                $row = Wait-Ready {
                    $window.FindAll($descendants, [System.Windows.Automation.Condition]::TrueCondition) |
                        Where-Object { $_.Current.IsEnabled -and $_.Current.Name -like 'sample-a*' -and
                            $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::Button } |
                        Select-Object -First 1
                } 'The scan did not report the selected project.'
                Invoke-Control $row 'sample-a project'
                Click 'Select for review'
                Click 'Review selection'
                Click 'Enroll and review quarantine'
                Wait-Ready { Find-Control 'Confirm managed quarantine' ([System.Windows.Automation.ControlType]::Button) } 'No managed quarantine review appeared.' | Out-Null
                Capture '01-installed-cleanup-review'
                Click 'Confirm managed quarantine'
                Wait-Records 'quarantined'
                Wait-RenderedOutcome
                Click 'Recovery Center'
                Wait-Ready { Find-Control 'Review managed restore' ([System.Windows.Automation.ControlType]::Button) } 'The persisted quarantine was not available.' | Out-Null
                if ($Operation -ne 'restore' -and (Find-Control 'Review permanent removal' ([System.Windows.Automation.ControlType]::Button))) {
                    throw 'Permanent removal was available before the initial waiting period elapsed.'
                }
                Capture '02-installed-quarantine'
            }
            'shell-restore' {
                Wait-Records 'quarantined'
                Click 'Recovery Center'
                Click 'Review managed restore'
                Wait-Ready { Find-Control 'Confirm managed restore' ([System.Windows.Automation.ControlType]::Button) } 'No managed restore review appeared.' | Out-Null
                Capture '03-installed-restore-review'
                Click 'Confirm managed restore'
                Wait-Records 'restored'
                Wait-RenderedOutcome
            }
            'shell-verify' {
                Wait-Records 'restored'
                Click 'Recovery Center'
                Wait-Ready {
                    $window.FindAll($descendants, [System.Windows.Automation.Condition]::TrueCondition) |
                        Where-Object { $_.Current.Name -eq 'Managed artifact restored' } | Select-Object -First 1
                } 'The reopened Recovery Center did not render the restoration.' | Out-Null
                Capture '04-installed-restored-after-restart'
            }
            'shell-disposition' {
                Wait-Records 'quarantined'
                Click 'Recovery Center'
                Wait-RemovalReview
                Click 'Review permanent removal'
                $field = Wait-Ready { Find-Control 'Type REMOVE to confirm permanent removal' ([System.Windows.Automation.ControlType]::Edit) } 'The irreversible phrase input is unavailable.'
                if (Find-Control 'Confirm permanent removal' ([System.Windows.Automation.ControlType]::Button)) {
                    throw 'Permanent removal accepted confirmation before typing the exact phrase.'
                }
                Capture '03-installed-irreversible-review'
                $field.SetFocus()
                $keys = New-Object -ComObject WScript.Shell
                $keys.SendKeys('REFUSE')
                if ((Find-Control 'Confirm permanent removal' ([System.Windows.Automation.ControlType]::Button))) {
                    throw 'Permanent removal accepted the wrong confirmation phrase.'
                }
                $field.SetFocus()
                $keys.SendKeys('^aREMOVE')
                Click 'Confirm permanent removal'
                if ($Operation -eq 'deny-delete') { Wait-Records 'remove_refused' }
                else { Wait-Records 'removed' }
                Wait-RenderedOutcome
                Capture '04-installed-disposition-outcome'
            }
            'shell-disposition-verify' {
                if ($Operation -eq 'deny-delete') { Wait-Records 'remove_refused' }
                else { Wait-Records 'removed' }
                Click 'Recovery Center'
                Wait-Ready {
                    $expected = if ($Operation -eq 'deny-delete') { 'remove refused' } else { 'Managed artifact permanently removed' }
                    $window.FindAll($descendants, [System.Windows.Automation.Condition]::TrueCondition) |
                        Where-Object { $_.Current.Name -eq $expected } | Select-Object -First 1
                } 'The reopened Recovery Center did not render the disposition result.' | Out-Null
                Capture '05-installed-disposition-after-restart'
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
        if ($Shell -and -not $process.HasExited) {
            [void]$process.CloseMainWindow()
            if (-not $process.WaitForExit(10000)) { $process.Kill(); throw 'Installed StackRinse did not exit normally.' }
        }
        if (-not $process.HasExited) { $process.Kill() }
        if (-not $process.WaitForExit(10000)) { throw 'Qualification desktop did not exit.' }
    }
}

if ($Shell) {
    Invoke-Workbench 'shell-quarantine'
    if ($Operation -eq 'restore') {
        Invoke-Workbench 'shell-restore'
        Invoke-Workbench 'shell-verify'
        $mode = 'verify-shell'
    } else {
        if ($Operation -eq 'deny-delete') { Set-FixtureDeleteDenial }
        Invoke-Workbench 'shell-disposition'
        Invoke-Workbench 'shell-disposition-verify'
        $mode = 'verify-disposition'
    }
    & $env:STACKRINSE_STAGE10_PYTHON -I -S $readEvidence $env:STACKRINSE_VHD_FIXTURE_ROOT $mode $evidence $Operation
    if ($LASTEXITCODE -ne 0) { throw 'The installed workflow could not verify the persisted operation and producer evidence.' }
    return
}
Invoke-Workbench 'quarantine'
Remove-Item Env:STACKRINSE_STAGE11_INITIALIZE
Invoke-Workbench 'recover'
Invoke-Workbench 'verify'
& $env:STACKRINSE_STAGE10_PYTHON -I -S $readEvidence $env:STACKRINSE_VHD_FIXTURE_ROOT verify $evidence
if ($LASTEXITCODE -ne 0) { throw 'The persisted native journal or measured free-space evidence could not be verified.' }
