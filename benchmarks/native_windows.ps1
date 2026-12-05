param(
    [Parameter(Mandatory = $true)][string]$Baseline,
    [Parameter(Mandatory = $true)][string]$Current,
    [Parameter(Mandatory = $true)][string]$Output
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or -not [Environment]::UserInteractive -or (Get-Process -Id $PID).SessionId -eq 0) {
    throw 'The benchmark requires an interactive disposable GitHub-hosted Windows runner.'
}
$knownFolders = @(
    [Environment]::GetFolderPath('ApplicationData'),
    [Environment]::GetFolderPath('LocalApplicationData')
)
if ($knownFolders | Where-Object { Test-Path (Join-Path $_ 'dev.klowzy.stackrinse') }) {
    throw 'An existing StackRinse application profile is outside the benchmark scope.'
}

Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes
$startScanName = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::NameProperty, 'New scan')
$profiles = Join-Path $env:RUNNER_TEMP 'stackrinse-release-memory'
New-Item -ItemType Directory -Path $profiles | Out-Null

function Get-Tree([int]$HostId, [string]$Profile) {
    # Restrict children to the benchmark host tree and its WebView2 profile.
    $snapshot = @(Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'")
    $known = [Collections.Generic.HashSet[int]]::new()
    [void]$known.Add($HostId)
    $added = $true
    while ($added) {
        $added = $false
        foreach ($child in $snapshot) {
            if ($known.Contains($child.ParentProcessId) -or
                ($child.CommandLine -and $child.CommandLine.IndexOf($Profile, [StringComparison]::OrdinalIgnoreCase) -ge 0)) {
                $added = $known.Add($child.ProcessId) -or $added
            }
        }
    }
    return @($known | Sort-Object)
}

function Measure-Tree([int]$HostId, [string]$Profile) {
    $identifiers = @(Get-Tree $HostId $Profile)
    $rows = @(Get-CimInstance Win32_PerfFormattedData_PerfProc_Process |
        Where-Object { $identifiers -contains [int]$_.IDProcess })
    if ($rows.Count -ne $identifiers.Count -or $rows.Count -lt 2) {
        throw 'The Windows performance counter query did not cover the host and WebView2 processes.'
    }
    foreach ($row in $rows) {
        $process = Get-Process -Id $row.IDProcess
        [pscustomobject]@{
            process = $process.Id
            start_filetime = $process.StartTime.ToFileTimeUtc()
            working_set = [long]$row.WorkingSet
            private_working_set = [long]$row.WorkingSetPrivate
            private_bytes = [long]$row.PrivateBytes
            cpu_ms = $process.TotalProcessorTime.TotalMilliseconds
        }
    }
}

function Measure-Application([string]$Label, [string]$Executable, [string]$Profile) {
    $env:WEBVIEW2_USER_DATA_FOLDER = $Profile
    $timer = [Diagnostics.Stopwatch]::StartNew()
    $app = Start-Process -FilePath (Resolve-Path -LiteralPath $Executable) -PassThru
    $process_ms = $timer.Elapsed.TotalMilliseconds
    try {
        $readyMs = $null
        do {
            $app.Refresh()
            if ($app.HasExited) { throw 'StackRinse exited before native readiness.' }
            if ($app.MainWindowHandle -ne [IntPtr]::Zero -and $app.Responding) {
                $window = [System.Windows.Automation.AutomationElement]::FromHandle($app.MainWindowHandle)
                $control = $window.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $startScanName)
                if ($control -and $control.Current.IsEnabled) { $readyMs = $timer.Elapsed.TotalMilliseconds }
            }
            if ($null -eq $readyMs) { Start-Sleep -Milliseconds 25 }
        } while ($null -eq $readyMs -and $timer.Elapsed.TotalSeconds -lt 40)
        if ($null -eq $readyMs) { throw 'The embedded scan control was not ready.' }

        Start-Sleep -Seconds 2
        $before = @(Measure-Tree $app.Id $Profile)
        $idle = [Diagnostics.Stopwatch]::StartNew()
        Start-Sleep -Seconds 8
        $after = @(Measure-Tree $app.Id $Profile)
        $idleMs = $idle.Elapsed.TotalMilliseconds
        $initial = @{}
        $before | ForEach-Object { $initial[$_.process] = $_ }
        $hostCpu = $null
        $webCpu = $null
        $stable = $before.Count -eq $after.Count
        foreach ($row in $after) {
            $earlier = $initial[$row.process]
            if (-not $earlier -or $earlier.start_filetime -ne $row.start_filetime) { $stable = $false }
        }
        if ($stable) {
            $hostCpu = 0.0
            $webCpu = 0.0
            foreach ($row in $after) {
                $cpu = ($row.cpu_ms - $initial[$row.process].cpu_ms) * 100 / $idleMs
                if ($row.process -eq $app.Id) { $hostCpu += $cpu } else { $webCpu += $cpu }
            }
        }
        $hostRow = $after | Where-Object process -eq $app.Id
        $webRows = $after | Where-Object process -ne $app.Id
        [pscustomobject]@{
            label = $Label
            profile = Split-Path -Leaf $Profile
            request_to_process_return_ms = $process_ms
            request_to_scan_control_ms = $readyMs
            idle_observation_ms = $idleMs
            host_working_set_bytes = $hostRow.working_set
            host_private_working_set_bytes = $hostRow.private_working_set
            host_private_bytes = $hostRow.private_bytes
            webview_working_set_bytes = ($webRows | Measure-Object -Property working_set -Sum).Sum
            webview_private_working_set_bytes = ($webRows | Measure-Object -Property private_working_set -Sum).Sum
            webview_private_bytes = ($webRows | Measure-Object -Property private_bytes -Sum).Sum
            host_idle_cpu_percent_of_one_core = $hostCpu
            webview_idle_cpu_percent_of_one_core = $webCpu
            webview_process_count = $webRows.Count
        }
        if (-not $app.CloseMainWindow() -or -not $app.WaitForExit(10000)) {
            throw 'The measured application did not exit through its normal window close.'
        }
        $deadline = [DateTime]::UtcNow.AddSeconds(8)
        do {
            $remaining = Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'" |
                Where-Object { $_.CommandLine -and $_.CommandLine.IndexOf($Profile, [StringComparison]::OrdinalIgnoreCase) -ge 0 }
            if ($remaining) { Start-Sleep -Milliseconds 250 }
        } while ($remaining -and [DateTime]::UtcNow -lt $deadline)
        if ($remaining) { throw 'The isolated WebView2 tree survived normal close.' }
    } finally {
        if (-not $app.HasExited) { Stop-Process -Id $app.Id -Force }
    }
}

$builds = @{ baseline = $Baseline; current = $Current }
$profilesByBuild = @{
    baseline = Join-Path $profiles 'baseline'
    current = Join-Path $profiles 'current'
}
$results = @(
    foreach ($build in @('baseline', 'current')) {
        Measure-Application "fresh_webview_$build" $builds[$build] $profilesByBuild[$build]
    }
    foreach ($build in @('current', 'baseline', 'baseline', 'current', 'current', 'baseline')) {
        Measure-Application "warm_webview_$build" $builds[$build] $profilesByBuild[$build]
    }
)
$versionKey = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
$runtimeVersion = Get-ItemPropertyValue -LiteralPath "HKLM:\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\$versionKey" -Name pv
$report = [pscustomobject]@{
    webview2_version = $runtimeVersion
    os_version = [Environment]::OSVersion.VersionString
    processor = (Get-CimInstance Win32_Processor | Select-Object -First 1).Name
    baseline_bytes = (Get-Item $Baseline).Length
    current_bytes = (Get-Item $Current).Length
    samples = $results
}
$json = $report | ConvertTo-Json -Depth 4
Set-Content -LiteralPath $Output -Value $json -Encoding UTF8
Write-Output $json
