# Runs all checks of GitHub on this PC, side by side. Usage: ./scripts/check.ps1
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
# Terminals opened before Rust was installed do not know cargo yet.
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { $env:PATH += ";$env:USERPROFILE\.cargo\bin" }

# Incremental builds would fill the disk with old copies.
$env:CARGO_INCREMENTAL = '0'

& cargo fmt --all --check
if ($LASTEXITCODE -ne 0) { throw 'Format failed' }

# Each has its own build folder; otherwise they would wait for each other.
$steps = [ordered]@{
    'Clippy'        = 'clippy --workspace --all-targets --features app-desktop/fake-camera --locked --target-dir target/clippy -- -D warnings'
    'Tests'         = 'test --workspace --locked'
    'Android check' = 'check -p flashback-ports -p flashback-core -p flashback-adapters -p flashback-platform-android --target aarch64-linux-android --locked --target-dir target/android'
    'iPhone check'  = 'clippy -p flashback-ports -p flashback-core -p flashback-adapters -p flashback-platform-ios --target aarch64-apple-ios --locked --target-dir target/ios -- -D warnings'
}
$logs = New-Item -ItemType Directory -Force 'target/check-logs'
$running = foreach ($name in $steps.Keys) {
    $log = Join-Path $logs.FullName ($name -replace ' ', '-')
    $process = Start-Process cargo $steps[$name] -PassThru -NoNewWindow -RedirectStandardOutput "$log.out" -RedirectStandardError "$log.err"
    $null = $process.Handle # Without this the exit code is lost.
    [pscustomobject]@{ Name = $name; Process = $process; Log = $log }
}
$failed = @()
foreach ($step in $running) {
    $step.Process.WaitForExit()
    Write-Host "== $($step.Name)"
    if ($step.Process.ExitCode -eq 0) {
        Get-Content "$($step.Log).out" | Select-String '^test result: .* [1-9]\d* passed' | ForEach-Object { Write-Host $_.Line }
    } else {
        Get-Content "$($step.Log).err", "$($step.Log).out" | Select-Object -Last 80 | Write-Host
        $failed += $step.Name
    }
}
if ($failed) { throw "Failed: $($failed -join ', ')" }
Write-Host 'All checks passed.'
