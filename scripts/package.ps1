# Builds the release version and packs it. Usage: ./scripts/package.ps1
# The result is target/dist/OpenFlashback-<version>-windows-x64.zip. It holds
# only the files named here, never your own filters. The
# folder next to it is for you: what you added there stays.
$ErrorActionPreference = 'Stop'
Set-Location (Split-Path $PSScriptRoot -Parent)
if (-not (Get-Command cargo -ErrorAction SilentlyContinue)) { $env:PATH += ";$env:USERPROFILE\.cargo\bin" }

& cargo build --release -p app-desktop --locked
if ($LASTEXITCODE -ne 0) { throw 'Build failed' }
$exe = Get-Item 'target/release/OpenFlashback.exe'
if ($exe.Length -gt 20MB) { throw "The program has $([math]::Round($exe.Length / 1MB, 1)) MB; the limit is 20 MB" }

$version = $exe.VersionInfo.ProductVersion
$name = "OpenFlashback-$version-windows-x64"
if (Test-Path 'target/package') { Remove-Item -Recurse -Force 'target/package' }
$folder = New-Item -ItemType Directory -Force "target/package/$name"
$null = New-Item -ItemType Directory "$folder/filters", 'target/dist' -Force
Copy-Item $exe, 'LICENSE', 'README.md' $folder
Copy-Item 'filters/README.md' "$folder/filters"
& "$PSScriptRoot/licenses.ps1" "$folder/LICENSES.txt"
Compress-Archive -Path $folder -DestinationPath "target/dist/$name.zip" -Force
Copy-Item -Recurse -Force $folder 'target/dist'
Get-Item "target/dist/$name.zip", "$folder/*.*" | ForEach-Object { Write-Host ('{0,8:N1} MB  {1}' -f ($_.Length / 1MB), $_.Name) }
