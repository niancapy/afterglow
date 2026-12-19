#requires -Version 7.0
$ErrorActionPreference = 'Stop'
$calls = [Collections.Generic.List[string]]::new()
function Invoke-RestMethod {
    param($Proxy, $Uri, $Method, $ContentType, $Body, $UserAgent, $TimeoutSec, $MaximumRedirection)
    $calls.Add("$Proxy|$($Uri.Host ?? ([uri]$Uri).Host)|$MaximumRedirection")
    throw [Net.Http.HttpRequestException]::new('synthetic transport failure')
}
$results = & "$PSScriptRoot/bangumi-probe.ps1" -Proxy 'http://127.0.0.1:8765'
if ($LASTEXITCODE -ne 1 -or $results.Count -ne 3 -or $calls.Count -ne 6) { throw '只读查询的失败或重试次数异常' }
foreach ($call in $calls) {
    if ($call -ne 'http://127.0.0.1:8765/|api.bgm.tv|0') { throw '请求没有沿用指定代理、授权站点或零重定向' }
}
'代理失联测试通过：每个搜索只通过同一代理重试一次。'
