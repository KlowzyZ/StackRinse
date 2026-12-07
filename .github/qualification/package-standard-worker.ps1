param([string]$Fixture, [string]$Python, [string]$User)
$ErrorActionPreference = 'Stop'
$identity = [Security.Principal.WindowsIdentity]::GetCurrent()
$principal = [Security.Principal.WindowsPrincipal]::new($identity)
if ($identity.Name.Split('\')[-1] -ine $User -or $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw 'The qualification did not start as the new standard user.'
}
$registration = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\$($identity.User.Value)"
$registered = Get-ItemPropertyValue -LiteralPath $registration -Name ProfileImagePath -ErrorAction SilentlyContinue
if (-not $registered) { throw 'Windows did not register a user profile for the disposable token.' }
$profileRoot = [Environment]::ExpandEnvironmentVariables($registered).TrimEnd('\')
$roaming = [Environment]::GetFolderPath('ApplicationData', 'DoNotVerify')
$local = [Environment]::GetFolderPath('LocalApplicationData', 'DoNotVerify')
foreach ($path in $roaming,$local) {
    if (-not $path -or -not $path.StartsWith("$profileRoot\", [StringComparison]::OrdinalIgnoreCase)) {
        throw 'Windows did not resolve AppData inside the profile registered to the disposable token.'
    }
}
New-Item -ItemType Directory -Path $roaming,$local -Force | Out-Null
$config = Join-Path $roaming 'dev.klowzy.stackrinse'
$data = Join-Path $local 'dev.klowzy.stackrinse'
$destination = Join-Path $local 'StackRinseQualification'
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'StackRinse/StackRinse.lnk'
if ((Test-Path $config) -or (Test-Path $data) -or (Test-Path $destination) -or (Test-Path $shortcut)) {
    throw 'The standard user is not a fresh application profile.'
}
Write-Output 'Verified a fresh profile with a non-administrator Windows token.'

function Install([string]$Directory) {
    $process = Start-Process -FilePath "$Fixture/candidate.exe" -ArgumentList @('/S', "/D=$Directory") -PassThru
    if (-not $process.WaitForExit(45000)) {
        $process.Kill()
        throw 'The installer did not exit before the test deadline.'
    }
    return $process.ExitCode
}

function Invoke-App([string]$Executable, [string]$Profile) {
    $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $Fixture $Profile
    $app = Start-Process -FilePath $Executable -PassThru
    try {
        $deadline = [DateTime]::UtcNow.AddSeconds(30)
        do {
            $app.Refresh()
            if ($app.HasExited) { throw "The native application stopped before readiness ($($app.ExitCode))." }
            if ($app.MainWindowHandle -ne [IntPtr]::Zero -and $app.Responding) { break }
            Start-Sleep -Milliseconds 250
        } while ([DateTime]::UtcNow -lt $deadline)
        if ($app.MainWindowHandle -eq [IntPtr]::Zero -or -not $app.Responding) {
            throw 'This hosted desktop did not expose a responsive window to the new standard user.'
        }
        Start-Sleep -Seconds 3
        if (-not $app.CloseMainWindow() -or -not $app.WaitForExit(10000)) {
            throw 'The application did not exit through normal window close.'
        }
    } finally {
        if (-not $app.HasExited) { Stop-Process -Id $app.Id -Force }
    }
}

$blocked = Join-Path $Fixture 'occupied'
[IO.File]::WriteAllText($blocked, 'keep this file')
$sentinel = (Get-FileHash -LiteralPath $blocked).Hash
$refusal = Install "$blocked\child"
if ($refusal -eq 0 -or (Get-FileHash -LiteralPath $blocked).Hash -ne $sentinel -or (Test-Path $shortcut)) {
    throw 'The blocked fresh installation path did not fail without changing the sentinel.'
}
Write-Output 'A blocked fresh installation failed and preserved its fixture sentinel.'

New-Item -ItemType Directory -Path $config,$data | Out-Null
$history = Join-Path $data 'scan-history.sqlite3'
$settings = Join-Path $config 'settings.json'
$workspace = Join-Path $Fixture 'Workspace'
New-Item -ItemType Directory -Path $workspace | Out-Null
@{ roots = @($workspace); appearance = 'light'; excludedNames = @('fixture-only'); protectedProjects = @($workspace) } |
    ConvertTo-Json -Compress | Set-Content -LiteralPath $settings -Encoding utf8NoBOM
& $Python "$Fixture/history.py" $history seed
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$journal = Join-Path $data 'recovery-operations.sqlite3'
'preserve the unreadable recovery fixture' | Set-Content -LiteralPath $journal -Encoding utf8NoBOM
$baselineSettings = (Get-FileHash -LiteralPath $settings).Hash
$baselineJournal = (Get-FileHash -LiteralPath $journal).Hash
Invoke-App "$Fixture/published/StackRinse.exe" 'published-webview'
& $Python "$Fixture/history.py" $history legacy
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
Write-Output 'The hash-pinned public portable alpha launched with the legacy profile.'

if ((Install $destination) -ne 0) { throw 'Fresh per-user NSIS installation failed.' }
$app = @(Get-ChildItem -LiteralPath $destination -Filter '*.exe' -File |
    Where-Object { $_.VersionInfo.ProductName -eq 'StackRinse' -and $_.Name -ne 'uninstall.exe' })
if ($app.Count -ne 1 -or -not (Test-Path -LiteralPath $shortcut)) {
    throw 'Per-user executable or Start Menu entry is missing.'
}
Invoke-App $app[0].FullName 'candidate-webview'
& $Python "$Fixture/history.py" $history migrated
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$historyHash = (Get-FileHash -LiteralPath $history).Hash
if ((Install $destination) -ne 0) { throw 'Same-version NSIS reinstallation failed.' }
$remove = Start-Process -FilePath "$destination/uninstall.exe" -ArgumentList '/S' -Wait -PassThru
if ($remove.ExitCode -ne 0 -or (Test-Path -LiteralPath $app[0].FullName) -or (Test-Path -LiteralPath $shortcut)) {
    throw 'Per-user uninstallation did not remove the app and its shortcut.'
}
if ((Get-FileHash -LiteralPath $settings).Hash -ne $baselineSettings -or
    (Get-FileHash -LiteralPath $journal).Hash -ne $baselineJournal -or
    (Get-FileHash -LiteralPath $history).Hash -ne $historyHash) {
    throw 'Reinstall or removal altered the preserved per-user data.'
}
Write-Output 'The installed candidate launched and migrated the public alpha history. Settings, history, and the recovery fixture survived reinstall and uninstall.'
