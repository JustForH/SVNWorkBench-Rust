# Build Windows package: dist/SVNWorkBench-<version>-windows-x86_64.zip
# Run on Windows (native Windows x64 toolchain).
$ErrorActionPreference = 'Stop'

if ($env:OS -ne 'Windows_NT') {
    throw 'build-windows.ps1 only supports running on Windows'
}

$Root = Split-Path -Parent (Split-Path -Parent $MyInvocation.MyCommand.Path)
Set-Location $Root

$versionMatch = Select-String -Path (Join-Path $Root 'Cargo.toml') -Pattern '^version = "([^"]+)"' | Select-Object -First 1
if (-not $versionMatch) {
    throw 'unable to read workspace version from Cargo.toml'
}
$Version = $versionMatch.Matches[0].Groups[1].Value

cargo build --release --locked -p svnwb
if ($LASTEXITCODE -ne 0) {
    throw "cargo build failed with exit code $LASTEXITCODE"
}

$Exe = Join-Path $Root 'target\release\svnworkbench.exe'
if (-not (Test-Path $Exe)) {
    throw "missing built executable: $Exe"
}

$Stage = Join-Path $Root 'dist\windows'
Remove-Item $Stage -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Path $Stage -Force | Out-Null
Copy-Item $Exe (Join-Path $Stage 'svnworkbench.exe')
Copy-Item (Join-Path $Root 'LICENSE') (Join-Path $Stage 'LICENSE')
Copy-Item (Join-Path $Root 'NOTICE') (Join-Path $Stage 'NOTICE')

$Out = Join-Path $Root "dist\SVNWorkBench-$Version-windows-x86_64.zip"
Remove-Item $Out -Force -ErrorAction SilentlyContinue
Compress-Archive -Path (Join-Path $Stage '*') -DestinationPath $Out -CompressionLevel Optimal
Write-Host "built $Out"
