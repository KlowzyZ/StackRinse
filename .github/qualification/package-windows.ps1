param([string]$Installer)

$ErrorActionPreference = 'Stop'
$destination = Join-Path $env:RUNNER_TEMP 'stackrinse-nsis'
$config = Join-Path $env:APPDATA 'dev.klowzy.stackrinse'
$data = Join-Path $env:LOCALAPPDATA 'dev.klowzy.stackrinse'
if ((Test-Path $config) -or (Test-Path $data) -or (Test-Path $destination)) {
    throw 'The installer qualification requires an unused disposable runner profile.'
}

function Invoke-Installer {
    $process = Start-Process -FilePath $Installer -ArgumentList @('/S', "/D=$destination") -PassThru
    if (-not $process.WaitForExit(90000)) {
        $process.Kill()
        throw 'The silent installer did not exit.'
    }
    if ($process.ExitCode -ne 0) { throw "Installation failed: $($process.ExitCode)" }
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
python .github/qualification/package-history.py $history seed
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$recovery = Join-Path $data 'recovery-operations.sqlite3'
'fixture for preserved unreadable recovery records' | Set-Content -LiteralPath $recovery -Encoding utf8NoBOM
$beforeSettings = (Get-FileHash $legacy).Hash
$beforeRecovery = (Get-FileHash $recovery).Hash
& "$PSScriptRoot/desktop-lifecycle-windows.ps1" -Executable $exe
python .github/qualification/package-history.py $history migrated
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
$beforeHistory = (Get-FileHash $history).Hash
Invoke-Installer

$uninstaller = Join-Path $destination 'uninstall.exe'
if (-not (Test-Path $uninstaller)) { throw 'Uninstaller missing.' }
$remove = Start-Process -FilePath $uninstaller -ArgumentList '/S' -Wait -PassThru
if ($remove.ExitCode -ne 0 -or (Test-Path $exe) -or (Test-Path $shortcut)) { throw 'The app or its shortcut survived uninstall.' }
if ((Get-FileHash $legacy).Hash -ne $beforeSettings -or (Get-FileHash $recovery).Hash -ne $beforeRecovery -or
    (Get-FileHash $history).Hash -ne $beforeHistory) { throw 'Per-user data changed during reinstall or uninstall.' }

@(
    'NSIS per-user installation, Start Menu entry and packaged app launch passed.'
    'Legacy history migrated in place. Settings, history and the recovery fixture survived same-version reinstall and uninstall.'
    'The hosted account token and installer are outside standard-user and publisher-signature qualification.'
) | Add-Content $env:GITHUB_STEP_SUMMARY
