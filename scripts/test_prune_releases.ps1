# Offline check of prune_releases.ps1 against a throwaway repository under the temp folder.
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$root = Join-Path ([IO.Path]::GetTempPath()) ('prune-test-' + [Guid]::NewGuid().ToString('N'))
$releases = Join-Path $root '.local/releases'
try {
    New-Item -ItemType Directory -Path $releases | Out-Null
    & git -C $root init -q
    $ids = 1..7 | ForEach-Object { "Maelstrom-2020010$_-000000-aaaaa$_" }
    foreach ($id in $ids) { New-Item -ItemType Directory -Path (Join-Path $releases $id) | Out-Null }
    Set-Content -LiteralPath (Join-Path $releases "$($ids[0]).zip") -Value 'zip'
    Set-Content -LiteralPath (Join-Path $root 'notes.md') -Value "tested $($ids[1])"
    Set-Content -LiteralPath (Join-Path $releases 'KEEP.txt') -Value $ids[2]
    Set-Content -LiteralPath (Join-Path $root '.local/legacy-archive-paths.txt') -Value "$($ids[0]).zip"
    New-Item -ItemType Directory -Path (Join-Path $releases 'hand-made'), (Join-Path $root 'outside') | Out-Null
    Set-Content -LiteralPath (Join-Path $root 'outside/data.txt') -Value 'keep'
    New-Item -ItemType Junction -Path (Join-Path $releases "$($ids[0])/link") -Target (Join-Path $root 'outside') | Out-Null
    & git -C $root add notes.md
    New-Item -ItemType Directory -Path (Join-Path $releases "$($ids[3])/Data") | Out-Null
    Set-Content -LiteralPath (Join-Path $releases "$($ids[3])/Data/pack.json") -Value 'user data'

    $script = Join-Path $PSScriptRoot 'prune_releases.ps1'
    & $script -Repo $root -Keep 2 -DryRun | Out-Null
    if (@(Get-ChildItem -LiteralPath $releases).Count -ne 10) { throw 'Dry run changed the folder.' }
    & $script -Repo $root -Keep 2 | Out-Null
    $left = @(Get-ChildItem -LiteralPath $releases -Name | Sort-Object)
    $expected = @($ids[1], $ids[2], $ids[3], $ids[5], $ids[6], "$($ids[0]).zip", 'hand-made', 'KEEP.txt' | Sort-Object)
    if (Compare-Object $expected $left) { throw "Unexpected survivors: $($left -join ', ')" }
    if (-not (Test-Path -LiteralPath (Join-Path $root 'outside/data.txt'))) { throw 'A link target was deleted.' }

    $failed = $false
    try { & $script -Repo (Join-Path ([IO.Path]::GetTempPath()) 'no-such-repo') | Out-Null } catch { $failed = $true }
    if ($failed) { throw 'A repository without releases should be a no-op.' }
    Remove-Item -LiteralPath (Join-Path $root '.git') -Recurse -Force
    New-Item -ItemType Directory -Path (Join-Path $releases $ids[0]) | Out-Null
    Set-Content -LiteralPath (Join-Path $root '.git') -Value 'gitdir: missing'
    try { & $script -Repo $root -Keep 2 2>$null | Out-Null } catch { $failed = $true }
    if (-not $failed -or -not (Test-Path -LiteralPath (Join-Path $releases $ids[0]))) { throw 'Unsearchable references must block deletion.' }
    Write-Output 'prune_releases: PASS'
} finally {
    if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force }
}
