param(
    [Parameter(Mandatory = $true)][string]$Executable,
    [string]$RecoveryState,
    [string]$Screenshot = "$env:RUNNER_TEMP/native-windows-stage7.png"
)

$ErrorActionPreference = 'Stop'
if (-not [Environment]::UserInteractive -or (Get-Process -Id $PID).SessionId -eq 0) {
    'Windows native window lifecycle skipped because the runner has no interactive desktop session.' |
        Add-Content $env:GITHUB_STEP_SUMMARY
    return
}

$runtime = '{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}'
$version = @('HKLM:\SOFTWARE\WOW6432Node', 'HKCU:\SOFTWARE') | ForEach-Object {
    Get-ItemPropertyValue -LiteralPath "$_\Microsoft\EdgeUpdate\Clients\$runtime" -Name pv -ErrorAction SilentlyContinue
} | Where-Object { $_ -and [version]$_ -gt [version]'0.0.0.0' } | Select-Object -First 1
if (-not $version) {
    'Windows native window lifecycle skipped because the runner lacks WebView2 Evergreen.' |
        Add-Content $env:GITHUB_STEP_SUMMARY
    return
}

$profile = Join-Path $env:RUNNER_TEMP "stackrinse-stage7-$([Guid]::NewGuid())"
$env:WEBVIEW2_USER_DATA_FOLDER = $profile
function Get-TestWebView {
    Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'" |
        Where-Object { $_.CommandLine -and $_.CommandLine.Contains($profile, [StringComparison]::OrdinalIgnoreCase) }
}

$app = Start-Process -FilePath (Resolve-Path -LiteralPath $Executable) -PassThru
try {
    $deadline = [DateTime]::UtcNow.AddSeconds(30)
    do {
        $app.Refresh()
        if ($app.HasExited) { throw 'StackRinse stopped before its native window became ready.' }
        $ready = $app.MainWindowHandle -ne [IntPtr]::Zero -and
            $app.MainWindowTitle -eq 'StackRinse' -and $app.Responding -and (Get-TestWebView)
        if ($ready) { break }
        Start-Sleep -Milliseconds 300
    } while ([DateTime]::UtcNow -lt $deadline)
    if (-not $ready) { throw 'The native StackRinse window or isolated WebView2 process did not become ready.' }

    $arguments = @('-Handle', $app.MainWindowHandle.ToInt64(), '-Screenshot', $Screenshot, '-Maximize')
    if ($RecoveryState) { $arguments += @('-RecoveryState', $RecoveryState) }
    & powershell.exe -NoProfile -NonInteractive -File "$PSScriptRoot/../release/windows-scan-ui.ps1" @arguments
    if ($LASTEXITCODE -eq 2) {
        'Windows UI Automation could not inspect WebView2 controls on this runner.' |
            Add-Content $env:GITHUB_STEP_SUMMARY
    } elseif ($LASTEXITCODE -ne 0) {
        throw 'Native scan mode UI Automation failed.'
    }

    if (-not $app.CloseMainWindow() -or -not $app.WaitForExit(10000)) {
        throw 'StackRinse did not exit after a normal Windows close request.'
    }
    $webViewClose = [Diagnostics.Stopwatch]::StartNew()
    $deadline = [DateTime]::UtcNow.AddSeconds(8)
    while ((Get-TestWebView) -and [DateTime]::UtcNow -lt $deadline) { Start-Sleep -Milliseconds 250 }
    $remaining = @(Get-TestWebView)
    if ($remaining.Count) {
        foreach ($process in $remaining) {
            $kind = [regex]::Match($process.CommandLine, '(?:^|\s)--type=([a-z-]+)(?:\s|$)').Groups[1].Value
            if (-not $kind) { $kind = 'browser-or-unclassified' }
            Write-Warning "Isolated WebView2 process remained after host exit (kind $kind, PID $($process.ProcessId), parent $($process.ParentProcessId))."
        }
        throw 'A WebView2 process survived normal close.'
    }
    Write-Output ('Isolated WebView2 shutdown verified {0:F0} ms after host exit.' -f $webViewClose.Elapsed.TotalMilliseconds)

    'Windows native lifecycle passed. Normal close exited StackRinse and its isolated WebView2 process.' |
        Add-Content $env:GITHUB_STEP_SUMMARY
    $global:LASTEXITCODE = 0
} finally {
    if (-not $app.HasExited) {
        Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue
    }
}
