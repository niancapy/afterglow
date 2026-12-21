#requires -Version 7.0
param([switch]$Online)
$ErrorActionPreference = 'Stop'
$PSNativeCommandUseErrorActionPreference = $false
$desktop = Join-Path $PSScriptRoot '../apps/desktop'
$results = [Collections.Generic.List[object]]::new()
$previousJobs = $env:CARGO_BUILD_JOBS
Push-Location -LiteralPath $desktop
try {
    $env:CARGO_BUILD_JOBS = '2'
    $checks = [ordered]@{
        '来源契约' = { node --test ../../tools/m0-contracts.test.mjs }
        '发布脚本' = { node --test ../../tools/release-scripts.test.mjs }
        '代理失联路由' = { pwsh -NoProfile -File ../../tools/m0-bangumi-route.test.ps1 }
        '存储' = { cargo test --locked --manifest-path ../../store/Cargo.toml }
        'Edge 交互' = { npm.cmd run test:ui }
        '桌面宿主' = { cargo test --locked --manifest-path src-tauri/Cargo.toml }
        'Windows 桌面构建' = { npm.cmd run desktop }
    }
    foreach ($name in $checks.Keys) {
        Write-Host "运行 $name"
        & $checks[$name] | Out-Host
        $results.Add([pscustomobject]@{检查=$name; 状态=if ($LASTEXITCODE -eq 0) {'通过'} else {'失败'}; 详情="退出码 $LASTEXITCODE"})
    }
    if ($Online) {
        $sources = [ordered]@{Bangumi='live_bangumi_targets'; '豆瓣'='live_douban_targets'; '微信读书'='live_weread_books'; IMDb='live_imdb_screen'; '起点'='live_qidian_books'; Steam='live_steam_game'; IGDB='live_igdb_game'}
        try {
            & "$PSScriptRoot/m0-bangumi.ps1" -WithProxy {
                foreach ($name in $sources.Keys) {
                    Write-Host "在线验收 $name"
                    $lines = @(cargo test --locked --manifest-path src-tauri/Cargo.toml $sources[$name] -- --ignored --nocapture 2>&1 | ForEach-Object { [string]$_ })
                    $exitCode = $LASTEXITCODE
                    $lines | Out-Host
                    if ($exitCode -eq 0 -and ($lines -match 'test result: ok\. 1 passed;')) {
                        $state = '通过'; $detail = $sources[$name]
                    } elseif ($name -eq 'IGDB' -and ($lines -match '保存 Twitch Client ID 和 Secret')) {
                        $state = '缺凭据'; $detail = '在数据源管理中配置 Twitch 应用凭据后重试'
                    } else {
                        $state = '失败'
                        $errors = @($lines | Where-Object {$_ -match 'HTTP \d{3}|Windows \d+|搜索失败|封面.*失败|详情.*失败|请求超时'} | Select-Object -First 3)
                        $detail = if ($errors.Count) { $errors -join ' / ' } else { "退出码 $exitCode，见 $($sources[$name]) 输出" }
                    }
                    $results.Add([pscustomobject]@{检查="在线 $name"; 状态=$state; 详情=$detail})
                }
            }
        } catch {
            $results.Add([pscustomobject]@{检查='在线运行环境'; 状态='失败'; 详情=$_.Exception.Message})
        }
    }
    $results | Format-Table -AutoSize -Wrap | Out-Host
    if ($results.Where({$_.状态 -ne '通过'}).Count) { exit 1 }
} finally {
    $env:CARGO_BUILD_JOBS = $previousJobs
    Pop-Location
}
exit 0
