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
$profileRoot = [IO.Path]::GetFullPath([Environment]::ExpandEnvironmentVariables($registered)).TrimEnd('\')
if ((Split-Path $profileRoot -Leaf) -ine $User -or -not (Test-Path -LiteralPath $profileRoot -PathType Container)) {
    throw 'The disposable account does not have its own registered profile directory.'
}

# Start-Process can inherit the invoking runner's environment even when it loads
# an alternate user's hive. Populate only this worker's environment from its own SID.
$env:USERPROFILE = $profileRoot
$env:APPDATA = Join-Path $profileRoot 'AppData\Roaming'
$env:LOCALAPPDATA = Join-Path $profileRoot 'AppData\Local'
$env:TEMP = Join-Path $env:LOCALAPPDATA 'Temp'
$env:TMP = $env:TEMP
New-Item -ItemType Directory -Path $env:APPDATA,$env:LOCALAPPDATA,$env:TEMP -Force | Out-Null

# Match the Windows API and flags used by the app's directories dependency.
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class QualificationKnownFolders {
    [DllImport("shell32.dll")]
    private static extern int SHGetKnownFolderPath(ref Guid folder, uint flags, IntPtr token, out IntPtr path);

    public static string Read(Guid folder) {
        IntPtr path;
        int result = SHGetKnownFolderPath(ref folder, 0, IntPtr.Zero, out path);
        try {
            Marshal.ThrowExceptionForHR(result);
            return Marshal.PtrToStringUni(path);
        } finally {
            Marshal.FreeCoTaskMem(path);
        }
    }
}
'@

function Read-ProfileFolder([string]$Kind, [Guid]$Id) {
    $value = [QualificationKnownFolders]::Read($Id)
    if (-not $value -or -not ([IO.Path]::GetFullPath($value)).StartsWith("$profileRoot\", [StringComparison]::OrdinalIgnoreCase)) {
        throw "Windows did not resolve the $Kind known folder inside the disposable profile."
    }
    return $value
}

$roaming = Read-ProfileFolder 'roaming AppData' '3EB685DB-65F9-4CF6-A03A-E3EF65729F3D'
$local = Read-ProfileFolder 'local AppData' 'F1B32785-6FBA-4FCF-9D55-7B8E7F157091'
$programs = Read-ProfileFolder 'Start Menu Programs' 'A77F5D77-2E2B-44C3-A6A2-ABA601054A51'
$config = Join-Path $roaming 'dev.klowzy.stackrinse'
$data = Join-Path $local 'dev.klowzy.stackrinse'
$destination = Join-Path $local 'StackRinseQualification'
$shortcut = Join-Path $programs 'StackRinse/StackRinse.lnk'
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
