#requires -Version 7.0
param([Parameter(Mandatory)][uri]$Proxy)
$ErrorActionPreference = 'Stop'
$request = @{ Proxy = $Proxy; UserAgent = 'Afterglow/0.1 (Windows M0 feasibility probe)'; TimeoutSec = 15; MaximumRedirection = 0 }
function Invoke-BangumiRead([hashtable]$Operation) {
    try { return Invoke-RestMethod @request @Operation }
    catch [System.Net.Http.HttpRequestException] {
        if ($_.Exception.Response -or $_.Exception.StatusCode) { throw }
        return Invoke-RestMethod @request @Operation
    }
}
$samples = @(
    @{ keyword = '三体'; types = @(1); id = 9585 },
    @{ keyword = '老友记'; types = @(2,6); id = 3864 },
    @{ keyword = '影之刃零'; types = @(4); id = 437526 }
)
$failed = $false
foreach ($sample in $samples) {
    $stage = 'search'
    $record = [ordered]@{ keyword = $sample.keyword; expected_id = $sample.id; checked_at = [datetimeoffset]::UtcNow.ToString('o') }
    try {
        $body = @{ keyword = $sample.keyword; sort = 'match'; filter = @{ type = $sample.types } } | ConvertTo-Json -Depth 4
        $offset = 0
        do {
            $page = Invoke-BangumiRead @{ Method = 'Post'; Uri = "https://api.bgm.tv/v0/search/subjects?limit=20&offset=$offset"; ContentType = 'application/json; charset=utf-8'; Body = $body }
            if ($page.data -isnot [array]) { throw 'invalid_search_response' }
            $card = $page.data | Where-Object { $_.id -eq $sample.id -and $_.type -in $sample.types } | Select-Object -First 1
            if ($card) { break }
            $offset += $page.data.Count
        } while ($page.data.Count -gt 0 -and $offset -lt 200 -and ($null -eq $page.total -or $offset -lt $page.total))
        if (!$card) { throw 'target_missing_in_checked_pages' }
        $record.offset = $offset
        $record.card = $card | Select-Object id,type,name,name_cn
        $stage = 'detail'
        $detail = Invoke-BangumiRead @{ Uri = "https://api.bgm.tv/v0/subjects/$($card.id)" }
        $record.detail = $detail | Select-Object id,type,name,name_cn
        if ($detail.id -ne $card.id -or $detail.type -ne $card.type) { throw 'detail_identity_mismatch' }
        if ($sample.id -eq 9585) {
            foreach ($key in '出版社','ISBN') {
                $value = ($detail.infobox | Where-Object key -eq $key).value
                $record[$key] = if ($value -is [string]) { $value } else { @($value.v) }
            }
            if ('重庆出版社' -notin @($record['出版社']) -or '9787536692930' -notin @($record.ISBN)) { throw 'edition_mismatch' }
        }
        $record.status = 'matched'
    } catch {
        $record.stage = $stage
        $record.status = if ($_.Exception.Response) { "HTTP_$([int]$_.Exception.Response.StatusCode)" } elseif ($_.Exception.Message -in 'invalid_search_response','target_missing_in_checked_pages','detail_identity_mismatch','edition_mismatch') { $_.Exception.Message } else { $_.Exception.GetType().Name }
        $failed = $true
    }
    $record | ConvertTo-Json -Compress -Depth 4
}
if ($failed) { exit 1 }
exit 0
