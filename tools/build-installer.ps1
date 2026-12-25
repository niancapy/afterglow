# Keep simple parameter binding so pwsh -File forwards Android's --debug verbatim.
param(
    [switch]$Offline,
    [switch]$Android,
    [ValidateSet('x64', 'arm64')][string]$Arch
)
$ErrorActionPreference = 'Stop'
if (-not $Android) {
    $hostArch = if ($env:PROCESSOR_ARCHITECTURE -eq 'ARM64' -or
        [Runtime.InteropServices.RuntimeInformation]::OSArchitecture -eq 'Arm64') { 'arm64' } else { 'x64' }
    $targets = @{ x64 = 'x86_64-pc-windows-msvc'; arm64 = 'aarch64-pc-windows-msvc' }
    if ($args) {
        if ($args.Count -ne 2 -or $args[0] -ne '--target' -or $args[1] -cnotin $targets.Values) {
            throw 'Expected --target x86_64-pc-windows-msvc or aarch64-pc-windows-msvc'
        }
        $targetArch = if ($args[1] -eq $targets.arm64) { 'arm64' } else { 'x64' }
        if ($Arch -and $Arch -ne $targetArch) { throw '-Arch and --target must match' }
        $Arch = $targetArch
    }
    $Arch = if ($Arch) { $Arch.ToLowerInvariant() } else { $hostArch }
    if ($Offline -and $Arch -eq 'arm64') {
        throw 'arm64 不支持 -Offline：tauri-bundler 2.12.6 会为非 x64 离线包误下载 x86 WebView2 运行时。'
    }
}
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
# libgit2 records header paths via __FILE__. ARM64 ring uses Clang, which rejects /d1trimfile.
if ($Arch -eq 'x64') {
    $cargoDir = $env:CARGO_HOME ?? (Join-Path $userDir '.cargo')
    $env:CFLAGS = "$env:CFLAGS `"/d1trimfile:$cargoDir`"".Trim()
    $env:CC_SHELL_ESCAPED_FLAGS = '1'
}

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
$targetDir = 'src-tauri/target'
if ($Arch -ne $hostArch -or $args) {
    $options += @('--target', $targets[$Arch])
    $targetDir = Join-Path $targetDir $targets[$Arch]
}
if ($Offline) {
    $options += @('--config', '{"bundle":{"windows":{"nsis":{"compression":"none"},"webviewInstallMode":{"type":"offlineInstaller"}}}}')
}
& node ./node_modules/@tauri-apps/cli/tauri.js @options
if ($LASTEXITCODE) { exit $LASTEXITCODE }

$version = $config.version
$name = "$($config.productName)_${version}"
$variant = if ($Offline) { 'offline' } else { 'standard' }
$dir = "$targetDir/release/bundle/nsis"
$source = "$dir/${name}_$Arch-setup.exe"
$signature = "$source.sig"
$destination = "$dir/${name}_windows_$Arch-$variant-setup.exe"
if (-not (Test-Path $source) -or -not (Test-Path $signature)) { throw "未找到 updater 产物：$source 或 $signature" }
Move-Item -LiteralPath $source -Destination $destination -Force
Move-Item -LiteralPath $signature -Destination "$destination.sig" -Force
if (-not $Offline) {
    $standardName = [IO.Path]::GetFileName($destination)
    $platform = if ($Arch -eq 'arm64') { 'windows-aarch64' } else { 'windows-x86_64' }
    $manifest = [ordered]@{
        version = $version
        notes = ""
        pub_date = (Get-Date).ToUniversalTime().ToString('o')
        platforms = [ordered]@{
            $platform = [ordered]@{
                signature = (Get-Content -Raw "$destination.sig").Trim()
                url = "https://github.com/niancapy/afterglow/releases/download/v$version/$standardName"
            }
        }
    }
    $manifestPath = Join-Path $dir 'latest.json'
    $manifest | ConvertTo-Json -Depth 5 | Set-Content -LiteralPath $manifestPath -Encoding utf8NoBOM
    Write-Host $manifestPath
}
Write-Host $destination
