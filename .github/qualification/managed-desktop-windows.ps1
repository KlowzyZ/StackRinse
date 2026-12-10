$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not $env:STACKRINSE_STAGE11_BOUND_VOLUME -or -not $env:STACKRINSE_VHD_FIXTURE_ROOT) {
    throw 'This executable is built exclusively for the bound disposable hosted VHD.'
}
$env:STACKRINSE_STAGE11_INITIALIZE = '1'
$env:STACKRINSE_STAGE12_PRACTICAL = '1'
$git = (Get-Command git.exe -CommandType Application | Select-Object -First 1).Source
if (-not $git) { throw 'The disposable tracked-file case requires Git.' }
& $env:STACKRINSE_STAGE10_PYTHON -I -S "$PSScriptRoot/managed-desktop-projects.py" $env:STACKRINSE_VHD_FIXTURE_ROOT $git
if ($LASTEXITCODE -ne 0) { throw 'Ordinary producer project setup failed.' }
cargo test --locked --release -p stackrinse-core --features managed-qualification --lib managed::tests:: -- --ignored --nocapture
if ($LASTEXITCODE -ne 0) { throw 'Managed backend adversarial qualification failed.' }

$evidence = Join-Path $env:RUNNER_TEMP 'stage12-evidence'
New-Item -Path $evidence -ItemType Directory | Out-Null
Copy-Item -LiteralPath (Join-Path $env:STACKRINSE_VHD_FIXTURE_ROOT 'stage12-projects/producer-evidence.json') -Destination $evidence
$env:TAURI_CONFIG = '{"identifier":"dev.klowzy.stackrinse.managed-qualification","bundle":{"active":false}}'
$target = Join-Path $env:GITHUB_WORKSPACE 'target-managed-qualification'
cargo build --locked --release -p stackrinse-desktop --features custom-protocol,managed-qualification --target-dir $target
if ($LASTEXITCODE -ne 0) { throw 'Optimized managed qualification could not be built.' }
$exe = (Resolve-Path (Join-Path $target 'release/stackrinse-desktop.exe')).Path
# UIAutomationClient is the Windows desktop framework used by the existing smoke probe.
powershell.exe -NoProfile -NonInteractive -File "$PSScriptRoot/managed-desktop-uia.ps1" -Executable $exe -Evidence $evidence
if ($LASTEXITCODE -ne 0) { throw 'Managed Windows UI Automation qualification failed.' }
