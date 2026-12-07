param([Parameter(Mandatory)][string]$Installer)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not $env:PUBLIC) {
    throw 'This qualification requires a disposable GitHub-hosted Windows VM.'
}
$nonce = [Guid]::NewGuid().ToString('N').Substring(0, 12)
$user = "sr$nonce"
$fixture = Join-Path $env:PUBLIC "stackrinse-$nonce"
if (Test-Path -LiteralPath $fixture) { throw 'The fixture must be new.' }
New-Item -ItemType Directory -Path $fixture | Out-Null
$secret = ConvertTo-SecureString ("Aa7!" + [Guid]::NewGuid().ToString() + "B%") -AsPlainText -Force
$created = New-LocalUser -Name $user -Password $secret -AccountNeverExpires -Description 'StackRinse disposable packaging fixture'
try {
    $identity = "$env:COMPUTERNAME\$user"
    Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $created
    $access = Get-Acl -LiteralPath $fixture
    $access.AddAccessRule([Security.AccessControl.FileSystemAccessRule]::new(
        $created.SID, 'Modify', 'ContainerInherit,ObjectInherit', 'None', 'Allow'))
    Set-Acl -LiteralPath $fixture -AclObject $access
    $archive = Join-Path $fixture 'published-alpha.zip'
    $official = 'https://github.com/KlowzyZ/StackRinse/releases/download/v0.1.0-alpha.1/StackRinse-v0.1.0-alpha.1-Windows-x64-Portable.zip'
    & curl.exe -fLsS --max-time 45 --proto '=https' --proto-redir '=https' $official -o $archive
    if ($LASTEXITCODE -ne 0 -or (Get-FileHash $archive -Algorithm SHA256).Hash -ine
        'd79e5ff5ec06cad184e4e6c05596cbd79b1f1a187a18c8e4ce3e59a4d259de83') {
        throw 'The pinned public alpha archive did not verify.'
    }
    Expand-Archive -LiteralPath $archive -DestinationPath (Join-Path $fixture 'published')
    Copy-Item -LiteralPath $Installer -Destination (Join-Path $fixture 'candidate.exe')
    Copy-Item "$PSScriptRoot/package-standard-worker.ps1" "$fixture/worker.ps1"
    Copy-Item "$PSScriptRoot/package-history.py" "$fixture/history.py"
    $python = (Get-Command python).Source
    $stdout = Join-Path $fixture 'stdout.txt'
    $stderr = Join-Path $fixture 'stderr.txt'
    $arguments = '-NoProfile -NonInteractive -File "{0}\worker.ps1" -Fixture "{0}" -Python "{1}" -User {2}' -f $fixture,$python,$user
    $options = @{
        FilePath = (Get-Command pwsh).Source
        Credential = [PSCredential]::new($identity, $secret)
        LoadUserProfile = $true
        ArgumentList = $arguments
        RedirectStandardOutput = $stdout
        RedirectStandardError = $stderr
        PassThru = $true
    }
    $process = Start-Process @options
    if (-not $process.WaitForExit(300000)) {
        $process.Kill()
        throw 'The disposable standard-user qualification did not finish.'
    }
    Get-Content -LiteralPath $stdout
    Get-Content -LiteralPath $stderr
    if ($process.ExitCode -ne 0) { throw "Standard-user qualification failed ($($process.ExitCode))." }
    Get-Content -LiteralPath $stdout | Add-Content $env:GITHUB_STEP_SUMMARY
} finally {
    Remove-LocalUser -SID $created.SID
}
