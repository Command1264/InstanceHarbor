#Requires -Version 7.0
# Moves the PDBs that release-packages.yml kept for a run into the local symbol folder (#118),
# so a stack of the released executables can be read later (docs/development.md, "PDB 保存位置").
# Run it when downloading the release files: the PDB artifacts expire after 7 days.
# Downloads with the GitHub CLI (`gh`, signed in). The downloaded files are only hashed, parsed
# and copied; save-release-symbols.ps1 checks each one against its index and PDB key first.
[CmdletBinding()]
param(
    # The workflow run ID, from the run's URL (.../actions/runs/<ID>).
    [Parameter(Mandatory)][ValidatePattern('^\d+$')][string]$Run,
    [string]$Repository = 'Command1264/InstanceHarbor',
    # Defaults to artifacts/symbols in the project folder that holds repo/ and worktrees/.
    [string]$Destination
)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $true

if (!(Get-Command gh -ErrorAction SilentlyContinue)) { throw 'The GitHub CLI (gh) is required to download the run artifacts.' }
$download = Join-Path ([IO.Path]::GetTempPath()) "instanceharbor-symbols-$Run-$([Guid]::NewGuid().ToString('N'))"
New-Item -ItemType Directory -Path $download | Out-Null
try {
    & gh run download $Run --repo $Repository --pattern 'InstanceHarbor-windows-*-symbols' --dir $download
    $stores = @(Get-ChildItem -LiteralPath $download -Directory | Where-Object Name -Match '^InstanceHarbor-windows-(x64|arm64)-symbols$')
    if (!$stores.Count) { throw "Run $Run has no PDB artifact (InstanceHarbor-windows-<architecture>-symbols); it may have expired." }
    $save = Join-Path $PSScriptRoot 'save-release-symbols.ps1'
    foreach ($store in $stores) {
        $arguments = @{ Store = $store.FullName }
        if ($Destination) { $arguments.Destination = $Destination }
        $saved = & $save @arguments
        "$($store.Name) -> $saved"
    }
} finally {
    Remove-Item -LiteralPath $download -Recurse -Force
}
