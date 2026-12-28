# Collects all texts of the app for translators. Usage: ./scripts/texts.ps1
# Needs Slint's tool once: cargo install slint-tr-extractor --version 1.19.1 --locked
$ErrorActionPreference = 'Stop'
Set-Location "$(Split-Path $PSScriptRoot -Parent)/crates/ui"
if (-not (Get-Command slint-tr-extractor -ErrorAction SilentlyContinue)) { $env:PATH += ";$env:USERPROFILE\.cargo\bin" }

$pages = Get-ChildItem ui -Recurse -Filter *.slint | Sort-Object FullName | ForEach-Object { (Resolve-Path $_.FullName -Relative) -replace '\\', '/' -replace '^\./', '' }
& slint-tr-extractor --no-default-translation-context --package-name OpenFlashback -o lang/flashback-ui.pot @pages
if ($LASTEXITCODE -ne 0) { throw 'The texts could not be collected' }
# The same file on every system.
$text = [IO.File]::ReadAllText("$PWD/lang/flashback-ui.pot").Replace("`r`n", "`n")
$text = [regex]::Replace($text, '(?m)^#:.*$', { param($line) $line.Value -replace '\\', '/' })
[IO.File]::WriteAllText("$PWD/lang/flashback-ui.pot", $text)
Write-Host 'Written: crates/ui/lang/flashback-ui.pot'
