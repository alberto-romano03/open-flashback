# Collects the licence texts of every Rust library inside the app.
# Usage: ./scripts/licenses.ps1 <output file>
param([Parameter(Mandatory)][string]$Output)
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { $env:PATH += ";$env:USERPROFILE\.cargo\bin" }

$metadata = & cargo metadata --format-version 1 --locked --filter-platform x86_64-pc-windows-msvc | ConvertFrom-Json
$packages = @{}
foreach ($package in $metadata.packages) { $packages["$($package.name) $($package.version)"] = $package }
$used = & cargo tree -p app-desktop --locked -e normal --prefix none --target x86_64-pc-windows-msvc --format '{p}' |
    ForEach-Object { if ($_ -match '^(\S+) v(\S+)') { "$($Matches[1]) $($Matches[2])" } } | Sort-Object -Unique

$texts = [ordered]@{}
$missing = @()
foreach ($name in $used) {
    $package = $packages[$name]
    if (-not $package) { throw "No details about $name" }
    if (-not $package.source) { continue } # Our own.
    $folder = Split-Path $package.manifest_path
    $files = @(Get-ChildItem $folder -Recurse -Depth 1 -File | Where-Object { $_.Name -match '^(licen[sc]e|copying|copyright|notice|unlicense)' -or $_.Directory.Name -eq 'LICENSES' })
    # Slint offers three licences. The app uses the royalty-free one.
    if ($package.license -match 'Slint') { $files = @($files | Where-Object Name -match 'Royalty') }
    if (-not $files) {
        $files = @(Get-ChildItem "$PSScriptRoot/licenses" -Filter '*.txt' | Where-Object { $package.name -match "^$([regex]::Escape($_.BaseName))(_|$)" })
    }
    if (-not $files) { $missing += "$name ($($package.license))"; continue }
    foreach ($file in $files) {
        $text = (Get-Content $file.FullName -Raw -Encoding UTF8).Replace("`r`n", "`n").Trim()
        if (-not $texts.Contains($text)) { $texts[$text] = @() }
        $texts[$text] += "$name ($($package.license))"
    }
}
if ($missing) { throw "No licence text for: $($missing -join ', '). Add it to scripts/licenses." }

$line = '=' * 78
$parts = @("Licences of the software and other works inside OpenFlashback`n")
foreach ($file in Get-ChildItem 'crates/ui/assets/licenses') {
    $text = (Get-Content $file.FullName -Raw -Encoding UTF8).Replace("`r`n", "`n").Trim()
    $parts += "$line`nIcons and fonts: $($file.BaseName)`n$line`n`n$text`n"
}
foreach ($text in $texts.Keys) {
    $parts += "$line`n$(($texts[$text] | Sort-Object -Unique) -join "`n")`n$line`n`n$text`n"
}
$path = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Output)
[IO.File]::WriteAllText($path, ($parts -join "`n"), (New-Object Text.UTF8Encoding $false))
Write-Host "$($used.Count) packages, $($texts.Count) different texts: $Output"
