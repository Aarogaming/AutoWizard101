<#
.SYNOPSIS
Removes old build outputs from .local/releases so they stop accumulating.
.DESCRIPTION
Only names the build scripts generate (Maelstrom-/Setup-<date>-<time>-<id>, optionally .zip) are
candidates; anything else is left alone. A candidate is kept when it is one of the newest -Keep builds
of its kind, is younger than a day (another build may still be writing it), is named in a tracked
file, in .local/releases/KEEP.txt or (zips) in the legacy teacher inventory, has a running process, or
holds files in its Data folder (a portable build stores the user's packs and recordings there).
If tracked files cannot be searched, nothing is deleted.
#>
param(
    [string]$Repo = (Join-Path $PSScriptRoot '..'),
    # Three of each kind leaves the current build and two to roll back to.
    [ValidateRange(1, 1000)][int]$Keep = 3,
    [string[]]$Protect = @(),
    [switch]$DryRun
)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$Repo = [IO.Path]::GetFullPath($Repo)
$releases = Join-Path $Repo '.local/releases'
if (-not (Test-Path -LiteralPath $releases -PathType Container)) { return }
$pattern = '^(?<id>(?<kind>Maelstrom|Setup)-(?<stamp>\d{8}-\d{6})-[0-9a-f]{6})(\.zip)?$'

# git grep exits 1 for "no match"; anything above that means the references are unknown.
$cited = @(& git -C $Repo grep -ohIE '(Maelstrom|Setup)-[0-9]{8}-[0-9]{6}-[0-9a-f]{6}')
if ($LASTEXITCODE -gt 1) { throw "Cannot search tracked files in $Repo; no release was removed." }
$global:LASTEXITCODE = 0
$pinFile = Join-Path $releases 'KEEP.txt'
$pins = @(if (Test-Path -LiteralPath $pinFile) { Get-Content -LiteralPath $pinFile | ForEach-Object { $_.Trim() } | Where-Object { $_ } })
$inventory = ''
foreach ($file in @('.local/legacy-archive-paths.txt', '.local/legacy-teachers/inventory.json')) {
    $path = Join-Path $Repo $file
    if (Test-Path -LiteralPath $path) { $inventory += Get-Content -LiteralPath $path -Raw }
}
$running = @(Get-Process | ForEach-Object { try { $_.Path } catch { } } | Where-Object { $_ })
$protected = @($Protect | ForEach-Object { [IO.Path]::GetFileName($_) })

$entries = @(Get-ChildItem -LiteralPath $releases -Force | Where-Object { $_.Name -cmatch $pattern } | ForEach-Object {
    $null = $_.Name -cmatch $pattern
    [pscustomobject]@{ Item = $_; Id = $Matches.id; Kind = $Matches.kind; Stamp = $Matches.stamp }
})
$newest = @($entries | Group-Object Kind | ForEach-Object {
    $_.Group | Sort-Object Stamp -Descending | Select-Object -ExpandProperty Id -Unique | Select-Object -First $Keep
})
$cutoff = (Get-Date).AddDays(-1).ToString('yyyyMMdd-HHmmss')
$removed = 0
foreach ($entry in $entries) {
    $item = $entry.Item
    if ($newest -ccontains $entry.Id -or $entry.Stamp -gt $cutoff -or $cited -ccontains $entry.Id) { continue }
    if ($pins -contains $entry.Id -or $pins -contains $item.Name -or $protected -contains $item.Name) { continue }
    if ($item.Name.EndsWith('.zip') -and $inventory.Contains($item.Name)) { continue }
    # A link is somebody's deliberate arrangement; leave it and whatever it points at.
    if ($item.Attributes -band [IO.FileAttributes]::ReparsePoint) { continue }
    if ($item.PSIsContainer) {
        $data = Join-Path $item.FullName 'Data'
        if ((Test-Path -LiteralPath $data) -and (Get-ChildItem -LiteralPath $data -Recurse -File -Force | Select-Object -First 1)) { continue }
    }
    $prefix = $item.FullName + [IO.Path]::DirectorySeparatorChar
    if ($running | Where-Object { $_.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase) }) { continue }
    if ($DryRun) { Write-Output "Would remove $($item.Name)"; $removed++; continue }
    try {
        # Directory.Delete removes links inside the folder without following them.
        if ($item.PSIsContainer) { [IO.Directory]::Delete($item.FullName, $true) } else { [IO.File]::Delete($item.FullName) }
        $removed++
    } catch { Write-Warning "Could not remove $($item.Name): $($_.Exception.Message)" }
}
Write-Output "Old releases $(if ($DryRun) { 'that would be removed' } else { 'removed' }): $removed"
