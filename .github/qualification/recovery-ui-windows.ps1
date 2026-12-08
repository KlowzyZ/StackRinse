param([Parameter(Mandatory)][string]$Executable)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'Recovery evidence inspection requires an isolated hosted runner profile.'
}
$evidence = @('vhd', 'runner') | ForEach-Object { Join-Path $env:RUNNER_TEMP "stage10-evidence/$_" } |
    Where-Object { Test-Path -LiteralPath (Join-Path $_ 'restored.sqlite3') -PathType Leaf } |
    Select-Object -First 1
if (-not $evidence) {
    'No generated operation evidence was available for the native recovery view.' | Add-Content $env:GITHUB_STEP_SUMMARY
    return
}
$local = [Environment]::GetFolderPath('LocalApplicationData')
if (-not $local) { throw 'The app data folder could not be verified on the hosted runner.' }
$data = Join-Path $local 'dev.klowzy.stackrinse'
New-Item -Path $data -ItemType Directory -Force | Out-Null
$journal = Join-Path $data 'recovery-operations.sqlite3'
foreach ($suffix in '', '-journal', '-wal', '-shm') {
    if (Test-Path -LiteralPath "$journal$suffix") { throw 'Expected an unused native recovery fixture profile.' }
}
foreach ($view in @(
    @{ File = 'recovery-operations.sqlite3'; State = 'Recorded in quarantine'; Capture = 'quarantined' },
    @{ File = 'restored.sqlite3'; State = 'Recorded as restored'; Capture = 'restored' }
)) {
    $source = Join-Path $evidence $view.File
    [IO.File]::Copy($source, $journal, $false)
    $hash = (Get-FileHash -LiteralPath $source -Algorithm SHA256).Hash
    try {
        & "$PSScriptRoot/desktop-lifecycle-windows.ps1" -Executable $Executable -RecoveryState $view.State `
            -Screenshot "$env:RUNNER_TEMP/stage10-recovery-$($view.Capture).png"
    } finally {
        if ((Get-FileHash -LiteralPath $journal -Algorithm SHA256).Hash -ne $hash) {
            throw 'The native recovery view changed the imported test journal.'
        }
        Remove-Item -LiteralPath $journal
    }
}
