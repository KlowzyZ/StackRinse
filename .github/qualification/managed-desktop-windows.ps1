$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not $env:STACKRINSE_STAGE11_BOUND_VOLUME -or -not $env:STACKRINSE_VHD_FIXTURE_ROOT) {
    throw 'This executable is built exclusively for the bound disposable hosted VHD.'
}
$env:STACKRINSE_STAGE11_INITIALIZE = '1'
cargo test --locked --release -p stackrinse-core --features managed-qualification --lib managed::tests:: -- --ignored --nocapture
if ($LASTEXITCODE -ne 0) { throw 'Managed backend adversarial qualification failed.' }
$evidence = Join-Path $env:RUNNER_TEMP 'stage11-evidence'
New-Item -Path $evidence -ItemType Directory | Out-Null
$env:TAURI_CONFIG = '{"identifier":"dev.klowzy.stackrinse.managed-qualification","bundle":{"active":false}}'
$target = Join-Path $env:GITHUB_WORKSPACE 'target-managed-qualification'
cargo build --locked --release -p stackrinse-desktop --features custom-protocol,managed-qualification --target-dir $target
if ($LASTEXITCODE -ne 0) { throw 'Optimized managed qualification could not be built.' }
$exe = (Resolve-Path (Join-Path $target 'release/stackrinse-desktop.exe')).Path
$listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
$listener.Start()
$port = $listener.LocalEndpoint.Port
$listener.Stop()
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=$port --remote-debugging-address=127.0.0.1"
$env:WEBVIEW2_USER_DATA_FOLDER = Join-Path $env:RUNNER_TEMP ('stackrinse-stage11-webview-' + [Guid]::NewGuid().ToString('N'))
$env:STACKRINSE_STAGE11_INITIALIZE = '1'
function Invoke-Workbench([string]$phase) {
    $process = Start-Process -FilePath $exe -PassThru
    try {
        node "$PSScriptRoot/managed-desktop-runner.mjs" $port $phase $evidence
        if ($LASTEXITCODE -ne 0) { throw "Managed desktop phase '$phase' failed." }
    } finally {
        if (-not $process.HasExited) { $process.Kill($true) }
        if (-not $process.WaitForExit(10000)) { throw 'Qualification desktop did not exit.' }
    }
}
Invoke-Workbench 'quarantine'
Remove-Item Env:STACKRINSE_STAGE11_INITIALIZE
Invoke-Workbench 'recover'
Invoke-Workbench 'verify'
