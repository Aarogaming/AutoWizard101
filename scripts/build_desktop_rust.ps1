<#
.SYNOPSIS
    Pure-Rust desktop build, knowledge-DB compilation, and per-user install staging script.
.DESCRIPTION
    Builds `maelstrom-runner` (`maelstrom-platform`) and `maelstrom-rust-preview` (`maelstrom-ide`)
    in Release mode with zero C# and zero bundled Python runtime, compiles the SQLite knowledge DB
    natively via `maelstrom-runner --build-knowledge-db`, and stages + SHA-256 verifies a per-user
    bundle via `maelstrom-runner --install-user` and `--verify-install`.
#>
[CmdletBinding()]
param(
    [string]$OutDir = "dist/maelstrom-rust",
    [switch]$SkipBuild,
    [switch]$WithW101Builtin,
    [switch]$WithColdSqliteDb
)

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
Push-Location $repoRoot
try {
    if (-not $SkipBuild) {
        Write-Host "[1/4] Building maelstrom-runner and maelstrom-rust-preview (Release, --locked)..."
        $runnerArgs = @("build", "--release", "--locked", "-p", "maelstrom-platform", "--bin", "maelstrom-runner")
        if ($WithW101Builtin) {
            $runnerArgs += @("--features", "w101-builtin")
        }
        cargo @runnerArgs
        if ($LASTEXITCODE -ne 0) { throw "building maelstrom-platform failed with exit code $LASTEXITCODE" }
        cargo build --release --locked -p maelstrom-ide --bin maelstrom-rust-preview
        if ($LASTEXITCODE -ne 0) { throw "building maelstrom-ide failed with exit code $LASTEXITCODE" }
    }

    $runnerExe = Join-Path $repoRoot "target/release/maelstrom-runner.exe"
    if (-not (Test-Path $runnerExe)) {
        throw "Expected runner binary not found at $runnerExe"
    }

    $stagePath = if ([System.IO.Path]::IsPathRooted($OutDir)) { $OutDir } else { Join-Path $repoRoot $OutDir }

    Write-Host "[2/4] Staging Pure-Rust per-user install into $stagePath..."
    & $runnerExe --install-user $stagePath
    if ($LASTEXITCODE -ne 0) { throw "--install-user failed with exit code $LASTEXITCODE" }

    $schemaPath = Join-Path $repoRoot "research/game_knowledge_schema.sql"
    if ($WithColdSqliteDb -and (Test-Path $schemaPath)) {
        $dbOut = Join-Path $stagePath "data/maelstrom_knowledge.db"
        Write-Host "[3/4] Compiling opt-in cold SQLite archive DB ($dbOut)..."
        & $runnerExe --build-knowledge-db $dbOut --schema $schemaPath
        if ($LASTEXITCODE -ne 0) { throw "--build-knowledge-db failed with exit code $LASTEXITCODE" }
    } else {
        Write-Host "[3/4] Skipping cold SQLite DB (.mpck cartridges + in-memory KnowledgeRevisionIndex + ArcSwap/rkyv are primary)."
    }

    Write-Host "[4/4] Verifying SHA-256 install manifest in $stagePath..."
    & $runnerExe --verify-install $stagePath
    if ($LASTEXITCODE -ne 0) { throw "--verify-install failed with exit code $LASTEXITCODE" }

    Write-Host "Pure-Rust desktop bundle ready at $stagePath (zero C#, zero Python)."
} finally {
    Pop-Location
}
