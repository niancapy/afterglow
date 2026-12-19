param([switch]$Offline)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '../apps/desktop')

# Keep local source directories out of Rust diagnostics embedded in release builds.
$root = (Resolve-Path '../..').Path
$flags = @(
    "--remap-path-prefix=$env:USERPROFILE=~"
    "--remap-path-prefix=$root=."
    "--remap-path-prefix=$(rustc --print sysroot)=rust"
)
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
# libgit2 also records C header paths via __FILE__.
$cargoDir = $env:CARGO_HOME ?? (Join-Path $env:USERPROFILE '.cargo')
$env:CFLAGS = "$env:CFLAGS `"/d1trimfile:$cargoDir`"".Trim()
$env:CC_SHELL_ESCAPED_FLAGS = '1'

$config = Get-Content 'src-tauri/tauri.conf.json' -Raw | ConvertFrom-Json
$options = @('build', '--bundles', 'nsis')
if ($Offline) {
    $options += @('--config', '{"bundle":{"windows":{"nsis":{"compression":"none"},"webviewInstallMode":{"type":"offlineInstaller"}}}}')
}
& node ./node_modules/@tauri-apps/cli/tauri.js @options
if ($LASTEXITCODE) { exit $LASTEXITCODE }

$name = "$($config.productName)_$($config.version)_x64"
$variant = if ($Offline) { 'offline' } else { 'light' }
$dir = 'src-tauri/target/release/bundle/nsis'
Move-Item -LiteralPath "$dir/$name-setup.exe" -Destination "$dir/$name-$variant-setup.exe" -Force
Write-Host "$dir/$name-$variant-setup.exe"
