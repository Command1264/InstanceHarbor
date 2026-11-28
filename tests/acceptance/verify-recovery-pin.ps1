[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Evidence,
    [string]$BinaryDirectory = (Join-Path $PSScriptRoot '../../src-tauri/target/debug'),
    # A build from before recovery pins were retired (1.1.0 or earlier). It creates
    # a key and starts a pinned run, so the current build can show that it reports
    # HostRestartRequired for that run and controls it after a restart (#96 stage 2).
    [string]$LegacyBinaryDirectory,
    # A development build only opens workspaces under InstanceHarbor Dev\workspaces.
    [string]$Workspace
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$Evidence = [IO.Path]::GetFullPath($Evidence)
if (Test-Path -LiteralPath $Evidence) { throw 'Choose a new evidence directory.' }
New-Item -ItemType Directory -Path $Evidence | Out-Null
$checks = [Collections.Generic.List[string]]::new()
$managers = [Collections.Generic.List[Diagnostics.Process]]::new()
$root = if ($Workspace) { [IO.Path]::GetFullPath($Workspace) } else { Join-Path $Evidence 'workspace' }
if ($Workspace -and (Test-Path -LiteralPath $root)) { throw 'Choose a new workspace directory.' }
$java = Join-Path $Evidence 'java.exe'

function Install-Copy([string]$from, [string]$folder) {
    $target = Join-Path $Evidence $folder
    New-Item -ItemType Directory -Path $target | Out-Null
    Copy-Item -LiteralPath (Join-Path $from 'ihctl.exe') -Destination $target
    # Host recovery hashes the CLI together with the GUI that sits beside it.
    $gui = @('InstanceHarborDev.exe', 'InstanceHarbor.exe') | Where-Object { Test-Path -LiteralPath (Join-Path $from $_) } | Select-Object -First 1
    if ($gui) {
        Copy-Item -LiteralPath (Join-Path $from $gui) -Destination $target
    } else {
        Copy-Item -LiteralPath (Join-Path $from 'instanceharbor-acceptance.exe') -Destination (Join-Path $target 'InstanceHarbor.exe')
    }
    Join-Path $target 'ihctl.exe'
}
function Check($condition, [string]$label) {
    if (!$condition) { throw "Check failed: $label" }
    $checks.Add($label)
}
function Ih([string]$cli, [string[]]$argv) {
    $reply = & $cli $root @argv 2>&1
    if ($LASTEXITCODE -ne 0) { throw "$reply" }
    ConvertFrom-Json -InputObject ($reply -join "`n") -NoEnumerate
}
function Ih-Error([string]$cli, [string[]]$argv) {
    $reply = & $cli $root @argv 2>&1
    if ($LASTEXITCODE -eq 0) { return $null }
    "$reply"
}
function Wait-For([scriptblock]$probe, [string]$label = 'fixture') {
    $until = [DateTime]::UtcNow.AddSeconds(20)
    do {
        $result = & $probe
        if ($result) { return $result }
        Start-Sleep -Milliseconds 100
    } while ([DateTime]::UtcNow -lt $until)
    throw "Observation timed out: $label"
}
function Published-Manager {
    $descriptor = Join-Path $root 'resident-manager.json'
    if (!(Test-Path -LiteralPath $descriptor)) { return $null }
    (Get-Content -LiteralPath $descriptor -Raw | ConvertFrom-Json).pid
}
function Start-Manager([string]$cli) {
    $attempt = $managers.Count + 1
    $process = Start-Process -FilePath $cli -ArgumentList @(('"' + $root + '"'), 'manager-serve') -WindowStyle Hidden -PassThru `
        -RedirectStandardOutput (Join-Path $Evidence "manager-$attempt.out") `
        -RedirectStandardError (Join-Path $Evidence "manager-$attempt.err")
    $managers.Add($process)
    Wait-For { (Published-Manager) -eq $process.Id } "Manager $attempt published" | Out-Null
    Start-Sleep -Milliseconds 250
    $process
}
function Stop-Manager {
    $id = Published-Manager
    if (!$id) { return }
    $process = Get-Process -Id $id -ErrorAction SilentlyContinue
    if (!$process) { return }
    # Ending the Manager process is what a crash or an update does to it.
    $process.Kill()
    if (!$process.WaitForExit(5000)) { throw 'Own Manager did not exit' }
}
function Pin([string]$name) { Join-Path $root "runs/$name/recovery-pin.json" }
function Start-Fixture([string]$cli, [string]$name) {
    New-Item -ItemType File -Path (Join-Path $root "instances/$name/fixture-ready") -Force | Out-Null
    # A request ID names one start, so the same run can be started again later.
    Ih $cli @('start', $name, ('start-' + [Guid]::NewGuid().ToString('N'))) | Out-Null
    Wait-For { $s = Ih $cli @('status', $name); if ($s.state -eq 'Listening' -and $s.run.id) { $s } } "$name listening"
}
function Stop-Fixture([string]$cli, [string]$name, [string]$run) {
    Ih $cli @('stop', $name, ('stop-' + [Guid]::NewGuid().ToString('N')), $run) | Out-Null
    Wait-For { (Ih $cli @('status', $name)).state -eq 'Stopped' } "$name stopped" | Out-Null
}

$cli = Install-Copy $BinaryDirectory 'current'
$legacy = if ($LegacyBinaryDirectory) { Install-Copy $LegacyBinaryDirectory 'legacy' }
& rustc --edition 2021 (Join-Path $PSScriptRoot '../controlled-server.rs') -o $java
if ($LASTEXITCODE -ne 0) { throw 'Fixture compilation failed.' }
Ih $cli @('init') | Out-Null
$names = @('fixture-plain')
if ($legacy) { $names += 'fixture-keyed', 'fixture-pinned' }
foreach ($name in $names) {
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $listener.Start()
    try { $port = $listener.LocalEndpoint.Port } finally { $listener.Stop() }
    $instance = Join-Path $root "instances/$name"
    New-Item -ItemType Directory -Path $instance | Out-Null
    Set-Content -LiteralPath (Join-Path $instance 'server.properties') -Value @("server-port=$port", 'server-ip=127.0.0.1')
    New-Item -ItemType File -Path (Join-Path $instance 'server.jar') | Out-Null
    @{name=$name; java=$java; port=$port; removed=$false} | ConvertTo-Json |
        Set-Content -LiteralPath (Join-Path $root "registry/$name.json")
}

$result = @{}
$keyFile = Join-Path $root 'recovery-key.dpapi.json'
try {
    # 1. A workspace without a key: no pin, and a restarted Manager stops the run.
    Check (!(Test-Path -LiteralPath $keyFile)) 'Workspace starts without a recovery key'
    Check ($null -ne (Ih-Error $cli @('recovery-key-status'))) 'Recovery key commands are removed'
    Start-Manager $cli | Out-Null
    $plain = Start-Fixture $cli 'fixture-plain'
    Check (!(Test-Path -LiteralPath (Pin 'fixture-plain')) -and !$plain.recoveryPinned) 'No-key start writes no recovery pin'
    Stop-Manager
    Start-Manager $cli | Out-Null
    Stop-Fixture $cli 'fixture-plain' $plain.run.id
    $checks.Add('No-key run stopped through a restarted Manager')

    if ($legacy) {
        # 2. A key file left by an earlier build changes nothing for this build.
        $key = (Ih $legacy @('recovery-key-rotate', 'none')).key
        Check ($key.generation -ge 1 -and (Test-Path -LiteralPath $keyFile)) 'Earlier build created a recovery key'
        $keyed = Start-Fixture $cli 'fixture-keyed'
        Check (!(Test-Path -LiteralPath (Pin 'fixture-keyed')) -and !$keyed.recoveryPinned) 'Start with a leftover key writes no recovery pin'
        Stop-Manager
        Start-Manager $cli | Out-Null
        Stop-Fixture $cli 'fixture-keyed' $keyed.run.id
        $checks.Add('Run in a workspace with a leftover key stopped through a restarted Manager')
        $result.keyedRun = $keyed.run.id

        # 3. A run pinned by an earlier build: this build reports that the server
        #    must be restarted and leaves it running. The earlier build stops it,
        #    then this build starts and controls it without a pin.
        Stop-Manager
        $pinned = Start-Fixture $legacy 'fixture-pinned'
        Check ((Test-Path -LiteralPath (Pin 'fixture-pinned')) -and $pinned.recoveryPinned) 'Legacy build pinned its run'
        $result.legacyManager = Published-Manager
        Stop-Manager
        Start-Manager $cli | Out-Null
        $refused = Ih-Error $cli @('stop', 'fixture-pinned', 'stop-pinned-current', $pinned.run.id)
        Check ("$refused" -match 'HostRestartRequired') 'Pinned run reports HostRestartRequired to this build'
        $same = Ih $cli @('status', 'fixture-pinned')
        Check ($same.run.id -eq $pinned.run.id -and $same.state -eq 'Listening') 'Pinned run keeps running after the refusal'
        Stop-Manager
        Start-Manager $legacy | Out-Null
        Stop-Fixture $legacy 'fixture-pinned' $pinned.run.id
        $checks.Add('Earlier build stopped its pinned run')
        Stop-Manager
        Start-Manager $cli | Out-Null
        $restarted = Start-Fixture $cli 'fixture-pinned'
        Check (!(Test-Path -LiteralPath (Pin 'fixture-pinned')) -and !$restarted.recoveryPinned) 'Restarted run has no pin'
        Stop-Manager
        Start-Manager $cli | Out-Null
        Stop-Fixture $cli 'fixture-pinned' $restarted.run.id
        $checks.Add('Restarted run stopped through a restarted Manager')
        Check (Test-Path -LiteralPath $keyFile) 'Recovery key file is not deleted automatically'
        $result.pinnedRun = $pinned.run.id
        $result.restartedRun = $restarted.run.id
    }
} finally {
    foreach ($name in $names) {
        $status = Ih $cli @('status', $name)
        if ($status.state -in 'Starting','Listening' -and $status.run.id) {
            $failed = Ih-Error $cli @('force-stop', $name, ('cleanup-' + [Guid]::NewGuid().ToString('N')), $status.run.id)
            if ($failed -and $legacy) {
                # Only the build that pinned a run can still stop it.
                Stop-Manager
                Start-Manager $legacy | Out-Null
                $null = Ih-Error $legacy @('force-stop', $name, ('cleanup-' + [Guid]::NewGuid().ToString('N')), $status.run.id)
            }
        }
    }
    Stop-Manager
}
foreach ($name in $names) {
    Check ((Ih $cli @('status', $name)).state -eq 'Stopped') "Stopped $name and released its port"
}
$result.passed = $true
$result.checks = $checks
$result | ConvertTo-Json -Depth 6 | Set-Content -LiteralPath (Join-Path $Evidence 'recovery-pin-result.json')
$checks
