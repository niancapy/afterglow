#requires -Version 7.0
param([switch]$SetSubscription, [switch]$Desktop, [scriptblock]$WithProxy)
$ErrorActionPreference = 'Stop'
$devDir = Join-Path $env:LOCALAPPDATA 'AfterglowDev'
$secretPath = Join-Path $devDir 'bangumi-subscription.dpapi'
$corePath = Join-Path $devDir 'mihomo.exe'
if ($SetSubscription) {
    $secret = Read-Host '输入开发订阅 HTTPS 地址' -AsSecureString
    $address = [Net.NetworkCredential]::new('', $secret).Password -as [uri]
    if (!$address.IsAbsoluteUri -or $address.Scheme -ne 'https') { throw '订阅需要绝对 HTTPS 地址' }
    [IO.Directory]::CreateDirectory($devDir) | Out-Null
    [IO.File]::WriteAllText($secretPath, (ConvertFrom-SecureString $secret))
    return
}
if (!(Test-Path -LiteralPath $secretPath)) { throw '请先用 -SetSubscription 保存开发订阅' }
if (!(Test-Path -LiteralPath $corePath)) { throw '开发目录缺少 mihomo.exe，安装步骤见 README' }

$runDir = Join-Path $devDir ([guid]::NewGuid().ToString('N'))
$providerPath = Join-Path $runDir 'nodes.txt'
$configPath = Join-Path $runDir 'config.yaml'
$core = $null
$previousPort = $env:AFTERGLOW_DEV_PROXY_PORT
try {
    $secret = Get-Content -LiteralPath $secretPath -Raw | ConvertTo-SecureString
    $address = [Net.NetworkCredential]::new('', $secret).Password -as [uri]
    if (!$address.IsAbsoluteUri -or $address.Scheme -ne 'https') { throw '开发订阅地址无效' }
    try {
        $content = (Invoke-WebRequest -NoProxy -MaximumRedirection 0 -Uri $address -UserAgent 'mihomo' -TimeoutSec 20).Content
        if ($content -is [byte[]]) { $content = [Text.Encoding]::UTF8.GetString($content) }
        $decoded = [Text.Encoding]::UTF8.GetString([Convert]::FromBase64String($content))
    } catch { throw '开发订阅下载或 Base64 解码失败' }
    $nodes = @($decoded -split '\r?\n' | Where-Object { $_ -cmatch '^(?:ss|vless|anytls|vmess|trojan|hysteria2|tuic)://\S+$' })
    if (!$nodes.Count) { throw '开发订阅中没有支持的代理节点' }
    [IO.Directory]::CreateDirectory($runDir) | Out-Null
    [IO.File]::WriteAllLines($providerPath, [string[]]$nodes)
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $listener.Start()
    try { $port = $listener.LocalEndpoint.Port } finally { $listener.Stop() }
    [IO.File]::WriteAllText($configPath, @"
port: $port
allow-lan: false
mode: rule
log-level: silent
proxy-providers:
  subscription:
    type: file
    path: ./nodes.txt
proxy-groups:
  - name: bangumi-dev
    type: fallback
    use: [subscription]
    empty-fallback: REJECT
    url: https://api.bgm.tv/
    interval: 300
rules:
  - DOMAIN,api.bgm.tv,bangumi-dev
  - DOMAIN,lain.bgm.tv,bangumi-dev
  - MATCH,REJECT
"@)
    $core = Start-Process -FilePath $corePath -ArgumentList @('-d', ('"' + $runDir + '"')) -WindowStyle Hidden -PassThru
    $ready = $false
    for ($attempt = 0; $attempt -lt 20 -and !$core.HasExited; $attempt++) {
        if (Get-NetTCPConnection -State Listen -LocalPort $port -OwningProcess $core.Id -ErrorAction SilentlyContinue) { $ready = $true; break }
        Start-Sleep -Milliseconds 200
    }
    if (!$ready) { throw '开发代理未能监听本机端口' }
    $env:AFTERGLOW_DEV_PROXY_PORT = [string]$port
    if ($WithProxy) { & $WithProxy; return }
    if ($Desktop) {
        $exe = Join-Path $PSScriptRoot '../apps/desktop/src-tauri/target/debug/afterglow.exe'
        if (!(Test-Path -LiteralPath $exe)) { throw '请先在 apps/desktop 运行 npm run desktop' }
        $app = Start-Process -FilePath $exe -PassThru
        $app.WaitForExit()
        exit $app.ExitCode
    }
    & "$PSScriptRoot/bangumi-probe.ps1" -Proxy "http://127.0.0.1:$port"
    exit $LASTEXITCODE
} finally {
    $env:AFTERGLOW_DEV_PROXY_PORT = $previousPort
    if ($core -and !$core.HasExited) { $core.Kill(); $core.WaitForExit() }
    if ((Test-Path -LiteralPath $runDir) -and (Split-Path ([IO.Path]::GetFullPath($runDir)) -Parent) -eq $devDir) {
        Remove-Item -LiteralPath $runDir -Recurse -Force
    }
}
