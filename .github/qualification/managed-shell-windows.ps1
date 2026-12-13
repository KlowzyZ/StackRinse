$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not $env:STACKRINSE_STAGE11_BOUND_VOLUME -or -not $env:STACKRINSE_VHD_FIXTURE_ROOT) {
    throw 'The installed qualification requires the bound disposable hosted VHD.'
}
$env:STACKRINSE_STAGE12_PRACTICAL = '1'
$env:VITE_STACKRINSE_MANAGED_SHELL = '1'
$git = (Get-Command git.exe -CommandType Application | Select-Object -First 1).Source
& $env:STACKRINSE_STAGE10_PYTHON -I -S "$PSScriptRoot/managed-desktop-projects.py" $env:STACKRINSE_VHD_FIXTURE_ROOT $git
if ($LASTEXITCODE -ne 0) { throw 'Disposable producer project setup failed.' }

$evidence = Join-Path $env:RUNNER_TEMP 'stage13-installed-evidence'
New-Item -Path $evidence -ItemType Directory | Out-Null
Copy-Item -LiteralPath (Join-Path $env:STACKRINSE_VHD_FIXTURE_ROOT 'stage12-projects/producer-evidence.json') -Destination $evidence
$env:CARGO_TARGET_DIR = Join-Path $env:GITHUB_WORKSPACE 'target-managed-shell'
Push-Location 'apps/stackrinse-desktop'
try {
    npm run tauri -- build --target x86_64-pc-windows-msvc --features managed-shell-qualification --bundles nsis --config src-tauri/tauri.shell-qualification.conf.json -- --locked
    if ($LASTEXITCODE -ne 0) { throw 'Could not build the optimized qualification installer.' }
} finally { Pop-Location }
$bundle = Join-Path $env:CARGO_TARGET_DIR 'x86_64-pc-windows-msvc/release/bundle/nsis'
$installer = @(Get-ChildItem -LiteralPath $bundle -Filter '*.exe')
if ($installer.Count -ne 1) { throw 'Expected one per-user qualification installer.' }
$destination = Join-Path $env:RUNNER_TEMP 'stackrinse-installed-qualification'
if (Test-Path $destination) { throw 'The installed fixture already exists.' }

$principal = [Security.Principal.WindowsPrincipal]::new([Security.Principal.WindowsIdentity]::GetCurrent())
$groups = whoami.exe /groups /fo csv /nh | ConvertFrom-Csv -Header Group,Type,Sid,Attributes
$integrity = @($groups | Where-Object Sid -like 'S-1-16-*' | ForEach-Object Sid)
$known = [Environment]::GetFolderPath([Environment+SpecialFolder]::ApplicationData)
$token = [ordered]@{
    integrity = $integrity
    administratorEnabled = $principal.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
    interactive = [Environment]::UserInteractive
    roamingProfileAvailable = [IO.Directory]::Exists($known)
    installerSha256 = (Get-FileHash -Algorithm SHA256 $installer[0].FullName).Hash
}
$token | ConvertTo-Json | Set-Content "$evidence/hosted-token.json"
if (-not $token.interactive -or -not $token.roamingProfileAvailable) { throw 'An interactive Windows profile is required.' }

try {
    $install = Start-Process $installer[0].FullName -ArgumentList "/S /D=$destination" -Wait -PassThru
    $exe = Join-Path $destination 'stackrinse-desktop.exe'
    if ($install.ExitCode -ne 0 -or -not (Test-Path -LiteralPath $exe)) { throw 'Qualification installer failed.' }
    powershell.exe -NoProfile -NonInteractive -File "$PSScriptRoot/managed-desktop-uia.ps1" -Executable $exe -Evidence $evidence -Shell
    if ($LASTEXITCODE -ne 0) { throw 'The installed native workflow did not pass.' }
} finally {
    $uninstaller = Join-Path $destination 'uninstall.exe'
    if (Test-Path -LiteralPath $uninstaller) {
        $uninstall = Start-Process $uninstaller -ArgumentList '/S' -Wait -PassThru
        if ($uninstall.ExitCode -ne 0 -or (Test-Path -LiteralPath $exe)) { throw 'Qualification uninstall did not complete.' }
    }
}
