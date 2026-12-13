param(
    [string]$Path = ".",
    [string[]]$Extensions = @(".cs",".py",".rs",".ps1",".md",".json",".txt",".yml",".yaml",".config",".htm",".html",".js"),
    [int]$MaxMatches = 50
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

function Matches-Secret {
    param($line)
    $patterns = @(
        "\bghp_[A-Za-z0-9]{20,}",
        "\bgithub_pat_[A-Za-z0-9_]{20,}",
        "\bAIza[0-9A-Za-z\-_]{20,}",
        "\bAKIA[0-9A-Z]{16}\b",
        "\bsk-[A-Za-z0-9]{20,}",
        "-----BEGIN PRIVATE KEY-----",
        "BEGIN RSA PRIVATE KEY"
    )
    foreach ($p in $patterns) {
        if ($line -match $p) { return $true }
    }
    return $false
}

$excludedNames = @('Stage2SessionRecorderTests.cs', 'MinecraftStarterSkeletonTests.cs', 'scan_for_secrets.ps1', 'ApiSender.cs')
$excludedSubpaths = @('DevTools\HandoffUtility\Program.cs', 'DevTools/HandoffUtility/Program.cs')
$findings = [System.Collections.Generic.List[object]]::new()

$tracked = @(git -C $Path ls-files 2>$null)
$candidateFiles = if ($tracked.Count -gt 0) {
    $tracked | ForEach-Object { Join-Path $Path $_ } | Where-Object { Test-Path $_ -PathType Leaf }
} else {
    Get-ChildItem -Path $Path -Recurse -File | ForEach-Object { $_.FullName }
}

foreach ($file in $candidateFiles) {
    $item = Get-Item -LiteralPath $file -ErrorAction SilentlyContinue
    if ($null -eq $item) { continue }
    if ($Extensions -notcontains $item.Extension) { continue }
    if ($excludedNames -contains $item.Name) { continue }
    $skip = $false
    foreach ($sub in $excludedSubpaths) { if ($item.FullName.EndsWith($sub, [StringComparison]::OrdinalIgnoreCase)) { $skip = $true; break } }
    if ($skip) { continue }
    if ($item.FullName -match '([\\/](\.git|\.local|target|bin|obj|node_modules|private)[\\/])') { continue }

    $i = 0
    foreach ($line in Get-Content -LiteralPath $file -ErrorAction SilentlyContinue) {
        $i++
        if (Matches-Secret $line) {
            $findings.Add([pscustomobject]@{
                File = $file
                Line = $i
                Text = $line
            })
            if ($findings.Count -ge $MaxMatches) { break }
        }
    }
    if ($findings.Count -ge $MaxMatches) { break }
}

if ($findings.Count -eq 0) {
    Write-Host "No secrets detected." -ForegroundColor Green
    exit 0
}

Write-Host "Potential secrets found:" -ForegroundColor Yellow
foreach ($m in $findings) {
    Write-Host ("{0}:{1}: {2}" -f $m.File, $m.Line, $m.Text)
}

Write-Host "If matches are third-party assets, redact or vendor them; do not commit real secrets." -ForegroundColor Yellow
exit 1
