# Test runner only. Every disk operation is bound to a newly-created VHD.
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or -not $env:RUNNER_TEMP) {
    throw 'Run this fixture in a disposable CI runner.'
}
foreach ($command in 'New-VHD', 'Mount-VHD', 'Get-VHD', 'Dismount-VHD') {
    if (-not (Get-Command $command -ErrorAction SilentlyContinue)) {
        "Isolated NTFS fixture unavailable because $command is missing." | Add-Content $env:GITHUB_STEP_SUMMARY
        return
    }
}
$fixture = Join-Path $env:RUNNER_TEMP ("stackrinse-ntfs-" + [Guid]::NewGuid().ToString('N'))
$image = Join-Path $fixture 'owned.vhdx'
$scope = Join-Path $fixture 'scan-scope'
$mount = Join-Path $scope 'mount'
New-Item -ItemType Directory -Path $fixture | Out-Null
New-Item -ItemType Directory -Path $scope, $mount | Out-Null
if (Test-Path -LiteralPath $image) { throw 'The VHD fixture path already exists.' }
try {
    try {
        New-VHD -Path $image -Dynamic -SizeBytes 128MB | Out-Null
        Mount-VHD -Path $image -PassThru | Out-Null
    } catch {
        "Isolated NTFS attachment unavailable on this runner. $($_.Exception.Message)" |
            Add-Content $env:GITHUB_STEP_SUMMARY
        Write-Warning "Isolated NTFS attachment unavailable: $_"
        return
    }
    $attachment = Get-VHD -Path $image
    if (-not $attachment.Attached -or
        $attachment.Path -ine $image -or
        $null -eq $attachment.DiskNumber -or
        $attachment.DiskNumber -le 0) {
        throw 'VHD attachment does not identify the new disposable disk.'
    }
    $disk = Get-Disk -Number $attachment.DiskNumber
    if ($disk.IsBoot -or $disk.IsSystem -or $disk.PartitionStyle -ne 'RAW' -or
        $disk.BusType -ne 'File Backed Virtual' -or $disk.Size -ne $attachment.Size) {
        throw 'The attached disk failed the disposable VHD identity checks.'
    }
    $partition = Initialize-Disk -InputObject $disk -PartitionStyle GPT -PassThru |
        New-Partition -UseMaximumSize -AssignDriveLetter
    if ($partition.DiskNumber -ne $attachment.DiskNumber -or -not $partition.DriveLetter) {
        throw 'The new partition is not on the verified disposable VHD.'
    }
    Format-Volume -Partition $partition -FileSystem NTFS -NewFileSystemLabel 'StackRinse fixture' -Confirm:$false | Out-Null
    Add-PartitionAccessPath -DiskNumber $partition.DiskNumber -PartitionNumber $partition.PartitionNumber -AccessPath "$mount\"
    $env:STACKRINSE_VHD_FIXTURE_ROOT = "$($partition.DriveLetter):\"
    $env:STACKRINSE_VHD_FIXTURE_ALIAS = $mount
    cargo test --locked -p stackrinse-core --test windows_handles -- isolated_vhd_mounted_boundary --exact --nocapture
    if ($LASTEXITCODE -ne 0) { throw 'The isolated NTFS fixture test failed.' }
    'Mounted-volume refusal and cross-volume rename refusal passed on a disposable NTFS VHD.' |
        Add-Content $env:GITHUB_STEP_SUMMARY
} finally {
    if (Test-Path -LiteralPath $image) {
        $attachment = Get-VHD -Path $image -ErrorAction SilentlyContinue
        if ($attachment -and $attachment.Attached) {
            Dismount-VHD -Path $image
        }
    }
}
