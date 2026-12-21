param([switch]$Offline, [switch]$Android)
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '../apps/desktop')

# Keep local source directories out of Rust diagnostics embedded in release builds.
$root = (Resolve-Path '../..').Path
$userDir = if ($env:USERPROFILE) { $env:USERPROFILE } else { $env:HOME }
$flags = @(
    "--remap-path-prefix=$userDir=~"
    "--remap-path-prefix=$root=."
    "--remap-path-prefix=$(rustc --print sysroot)=rust"
)
if ($LASTEXITCODE) { exit $LASTEXITCODE }
if ($Android) {
    # Cargo's encoded flags take precedence over Tauri's Android linker defaults.
    $native = @('-Clink-arg=-landroid', '-Clink-arg=-llog', '-Clink-arg=-lOpenSLES')
    $env:CARGO_ENCODED_RUSTFLAGS = ($native + $flags) -join [char]31
    $env:CARGO_PROFILE_RELEASE_STRIP = 'symbols'
    $env:CC_SHELL_ESCAPED_FLAGS = '1'
    $env:CFLAGS_aarch64_linux_android = "`"-ffile-prefix-map=$userDir=~`" `"-ffile-prefix-map=$root=.`""
    $env:CFLAGS_x86_64_linux_android = $env:CFLAGS_aarch64_linux_android
    $androidOptions = $args
    if ($androidOptions -notcontains '--target' -and $androidOptions -notcontains '-t') {
        $androidOptions += @('--target', 'aarch64', 'x86_64')
    }
    & node ./node_modules/@tauri-apps/cli/tauri.js android build --apk @androidOptions
    exit $LASTEXITCODE
}
$env:CARGO_ENCODED_RUSTFLAGS = $flags -join [char]31
# libgit2 also records C header paths via __FILE__.
$cargoDir = $env:CARGO_HOME ?? (Join-Path $userDir '.cargo')
$env:CFLAGS = "$env:CFLAGS `"/d1trimfile:$cargoDir`"".Trim()
$env:CC_SHELL_ESCAPED_FLAGS = '1'

$config = Get-Content 'src-tauri/tauri.conf.json' -Raw | ConvertFrom-Json
if (-not $env:TAURI_SIGNING_PRIVATE_KEY) {
    $defaultKey = Join-Path $userDir '.afterglow/updater.key'
    if ($env:TAURI_SIGNING_PRIVATE_KEY_PATH) {
        $env:TAURI_SIGNING_PRIVATE_KEY = $env:TAURI_SIGNING_PRIVATE_KEY_PATH
    } elseif (Test-Path -LiteralPath $defaultKey -PathType Leaf) {
        $env:TAURI_SIGNING_PRIVATE_KEY = $defaultKey
    } else {
        throw '设置 TAURI_SIGNING_PRIVATE_KEY 或 TAURI_SIGNING_PRIVATE_KEY_PATH 后再构建签名更新包。'
    }
}
$options = @('build', '--bundles', 'nsis')
if ($Offline) {
    $options += @('--config', '{"bundle":{"windows":{"nsis":{"compression":"none"},"webviewInstallMode":{"type":"offlineInstaller"}}}}')
}
& node ./node_modules/@tauri-apps/cli/tauri.js @options
if ($LASTEXITCODE) { exit $LASTEXITCODE }

$version = $config.version
$name = "$($config.productName)_${version}_x64"
$variant = if ($Offline) { 'offline' } else { 'standard' }
$dir = 'src-tauri/target/release/bundle/nsis'
$source = "$dir/$name-setup.exe"
$signature = "$source.sig"
$destination = "$dir/$name-$variant-setup.exe"
if (-not (Test-Path $source) -or -not (Test-Path $signature)) { throw "未找到 updater 产物：$source 或 $signature" }
Move-Item -LiteralPath $source -Destination $destination -Force
Move-Item -LiteralPath $signature -Destination "$destination.sig" -Force
if (-not $Offline) {
    $standardName = [IO.Path]::GetFileName($destination)
    $manifest = [ordered]@{
        version = $version
        notes = ""
        pub_date = (Get-Date).ToUniversalTime().ToString('o')
        platforms = [ordered]@{
            'windows-x86_64' = [ordered]@{
                signature = Get-Content -Raw "$destination.sig"
                url = "https://github.com/niancapy/afterglow/releases/download/v$version/$standardName"
            }
        }
    }
    $manifestPath = Join-Path $dir 'latest.json'
    $manifest | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $manifestPath -Encoding utf8NoBOM
    Write-Host $manifestPath
}
Write-Host $destination
