param([string]$Installer, [switch]$VerifyPublishedAlpha, [switch]$VerifyRefusedInstall)

$ErrorActionPreference = 'Stop'
if (($VerifyPublishedAlpha -or $VerifyRefusedInstall) -and
    ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted')) {
    throw 'Extended package qualification requires a fresh disposable Windows runner.'
}
$destination = Join-Path $env:RUNNER_TEMP 'stackrinse-nsis'
$config = Join-Path $env:APPDATA 'dev.klowzy.stackrinse'
$data = Join-Path $env:LOCALAPPDATA 'dev.klowzy.stackrinse'
if ((Test-Path $config) -or (Test-Path $data) -or (Test-Path $destination)) {
    throw 'The installer qualification requires an unused disposable runner profile.'
}

function Invoke-InstallerProcess([string]$Directory, [int]$TimeoutMs) {
    $process = Start-Process -FilePath $Installer -ArgumentList @('/S', "/D=$Directory") -PassThru
    if (-not $process.WaitForExit($TimeoutMs)) {
        $process.Kill()
        throw 'The silent installer did not exit.'
    }
    return $process.ExitCode
}

function Invoke-Installer {
    $status = Invoke-InstallerProcess $destination 90000
    if ($status -ne 0) { throw "Installation failed: $status" }
}

function Invoke-PublishedAlpha {
    $fixture = Join-Path $env:RUNNER_TEMP "stackrinse-published-$([Guid]::NewGuid().ToString('N'))"
    New-Item -ItemType Directory -Path $fixture | Out-Null
    $archive = Join-Path $fixture 'published-alpha.zip'
    $official = 'https://github.com/KlowzyZ/StackRinse/releases/download/v0.1.0-alpha.1/StackRinse-v0.1.0-alpha.1-Windows-x64-Portable.zip'
    & curl.exe -fLsS --max-time 45 --max-filesize 35000000 --proto '=https' --proto-redir '=https' $official -o $archive
    if ($LASTEXITCODE -ne 0 -or (Get-FileHash -LiteralPath $archive -Algorithm SHA256).Hash -ine
        'd79e5ff5ec06cad184e4e6c05596cbd79b1f1a187a18c8e4ce3e59a4d259de83') {
        throw 'The pinned public alpha archive did not verify.'
    }
    Expand-Archive -LiteralPath $archive -DestinationPath (Join-Path $fixture 'published')
    $env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $fixture 'webview'
    $app = Start-Process -FilePath "$fixture/published/StackRinse.exe" -PassThru
    try {
        $deadline = [DateTime]::UtcNow.AddSeconds(35)
        do {
            $app.Refresh()
            if ($app.HasExited) { throw "The public alpha stopped before readiness ($($app.ExitCode))." }
            $ready = $app.MainWindowHandle -ne [IntPtr]::Zero -and $app.MainWindowTitle -eq 'StackRinse' -and $app.Responding -and
                (Get-CimInstance Win32_Process -Filter "Name = 'msedgewebview2.exe'" | Where-Object {
                    $_.CommandLine -and $_.CommandLine.Contains($env:WEBVIEW2_USER_DATA_FOLDER, [StringComparison]::OrdinalIgnoreCase)
                })
            if ($ready) { break }
            Start-Sleep -Milliseconds 250
        } while ([DateTime]::UtcNow -lt $deadline)
        if (-not $ready) { throw 'The public alpha window and isolated WebView2 did not become ready.' }
        if (-not $app.CloseMainWindow() -or -not $app.WaitForExit(10000)) {
            throw 'The public alpha did not exit after a normal window close.'
        }
    } finally {
        if (-not $app.HasExited) { Stop-Process -Id $app.Id -Force }
    }
    python "$PSScriptRoot/package-history.py" $history legacy
    if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
    'The hash-pinned public portable alpha launched and preserved the version-one history.' | Add-Content $env:GITHUB_STEP_SUMMARY
}

Invoke-Installer
$shortcut = Join-Path ([Environment]::GetFolderPath('Programs')) 'StackRinse/StackRinse.lnk'
if (-not (Test-Path $shortcut)) { throw 'The current user Start Menu shortcut is missing.' }
$installed = @(Get-ChildItem $destination -Filter '*.exe' -File | Where-Object { $_.VersionInfo.ProductName -eq 'StackRinse' -and $_.Name -notlike 'uninstall*' })
if ($installed.Count -ne 1) { throw 'The installed application executable is missing or ambiguous.' }
$exe = $installed[0].FullName
foreach ($name in @('LICENSE', 'THIRD-PARTY-NOTICES.txt', 'BUILD.txt')) {
    if (-not (Test-Path (Join-Path $destination $name))) { throw "Package notice missing: $name" }
}
node .github/release/verify-embedded.mjs "target/$env:TARGET/release" apps/stackrinse-desktop/dist apps/stackrinse-desktop/src-tauri/icons/icon.ico $exe
if ($LASTEXITCODE -ne 0 -or (Get-AuthenticodeSignature $exe).Status -ne 'NotSigned') {
    throw 'The installed executable did not pass unsigned package integrity verification.'
}

New-Item -ItemType Directory -Path $config,$data | Out-Null
$legacy = Join-Path $config 'settings.json'
'{"appearance":"light","excludedNames":["fixture-only"]}' | Set-Content -LiteralPath $legacy -Encoding utf8NoBOM
$history = Join-Path $data 'scan-history.sqlite3'
python "$PSScriptRoot/package-history.py" $history seed
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$recovery = Join-Path $data 'recovery-operations.sqlite3'
'fixture for preserved unreadable recovery records' | Set-Content -LiteralPath $recovery -Encoding utf8NoBOM
$beforeSettings = (Get-FileHash $legacy).Hash
$beforeRecovery = (Get-FileHash $recovery).Hash
if ($VerifyPublishedAlpha) { Invoke-PublishedAlpha }
& "$PSScriptRoot/desktop-lifecycle-windows.ps1" -Executable $exe
python "$PSScriptRoot/package-history.py" $history migrated
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$beforeHistory = (Get-FileHash $history).Hash
Invoke-Installer

$uninstaller = Join-Path $destination 'uninstall.exe'
if (-not (Test-Path $uninstaller)) { throw 'Uninstaller missing.' }
$remove = Start-Process -FilePath $uninstaller -ArgumentList '/S' -Wait -PassThru
if ($remove.ExitCode -ne 0 -or (Test-Path $exe) -or (Test-Path $shortcut)) { throw 'The app or its shortcut survived uninstall.' }

if ($VerifyRefusedInstall) {
    $sentinel = Join-Path $env:RUNNER_TEMP "stackrinse-blocked-$([Guid]::NewGuid().ToString('N'))"
    'Preserve the existing file.' | Set-Content -LiteralPath $sentinel -Encoding utf8NoBOM
    $beforeSentinel = (Get-FileHash -LiteralPath $sentinel).Hash
    $blocked = "$sentinel\child"
    $status = Invoke-InstallerProcess $blocked 45000
    $sentinelPreserved = (Test-Path -LiteralPath $sentinel -PathType Leaf) -and
        (Get-FileHash -LiteralPath $sentinel).Hash -eq $beforeSentinel
    $destinationCreated = Test-Path -LiteralPath $blocked
    $shortcutCreated = Test-Path -LiteralPath $shortcut
    Write-Output "Blocked install exit $status, sentinel preserved $sentinelPreserved, destination created $destinationCreated, shortcut created $shortcutCreated."
    if ($shortcutCreated) {
        $target = (New-Object -ComObject WScript.Shell).CreateShortcut($shortcut).TargetPath
        Write-Output "Unexpected shortcut targets requested folder $($target.StartsWith("$blocked\", [StringComparison]::OrdinalIgnoreCase)) or prior folder $($target.StartsWith("$destination\", [StringComparison]::OrdinalIgnoreCase))."
    }
    if (-not $sentinelPreserved -or $destinationCreated -or $shortcutCreated) {
        throw 'The blocked installer changed its sentinel, destination or Start Menu state.'
    }
    if ($status -eq 0) { throw 'The blocked installer returned success.' }
    "The blocked destination was refused (exit $status), with the fixture sentinel and shortcut state preserved." |
        Tee-Object -FilePath $env:GITHUB_STEP_SUMMARY -Append
}
if ((Get-FileHash $legacy).Hash -ne $beforeSettings -or (Get-FileHash $recovery).Hash -ne $beforeRecovery -or
    (Get-FileHash $history).Hash -ne $beforeHistory) { throw 'Per-user data changed during reinstall or uninstall.' }

@(
    'NSIS per-user installation, Start Menu entry and packaged app launch passed.'
    'Legacy history migrated in place. Settings, history and the recovery fixture survived same-version reinstall and uninstall.'
    'The hosted account token and installer are outside standard-user and publisher-signature qualification.'
) | Add-Content $env:GITHUB_STEP_SUMMARY
