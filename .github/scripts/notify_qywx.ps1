param(
    [Parameter(Mandatory = $true)]
    [ValidateSet('success', 'failure')]
    [string]$Status
)

# 发布结果推送企业微信机器人：未配置或发送失败均不影响发布流程
$ErrorActionPreference = 'Continue'
$utf8NoBom = [System.Text.UTF8Encoding]::new($false)
$OutputEncoding = $utf8NoBom
[Console]::OutputEncoding = $utf8NoBom

$webhook = $env:WEBHOOK
if ([string]::IsNullOrWhiteSpace($webhook)) {
    Write-Host '未配置 QYWX_WEBHOOK_URL，跳过通知'
    exit 0
}

$repoRoot = Split-Path -Parent (Split-Path -Parent $PSScriptRoot)
$repo = if ([string]::IsNullOrWhiteSpace($env:GITHUB_REPOSITORY)) { 'janycode/avcbd' } else { $env:GITHUB_REPOSITORY }
$branch = if ([string]::IsNullOrWhiteSpace($env:GITHUB_REF_NAME)) { 'main' } else { $env:GITHUB_REF_NAME }
$server = if ([string]::IsNullOrWhiteSpace($env:GITHUB_SERVER_URL)) { 'https://github.com' } else { $env:GITHUB_SERVER_URL.TrimEnd('/') }
$runId = $env:GITHUB_RUN_ID
$tag = if ([string]::IsNullOrWhiteSpace($env:TAG)) { '' } else { $env:TAG.Trim() }

function Get-CommitInfo {
    # 1. push 取 before..sha 区间；手动触发或 before 为全零时回退最近一条
    # 2. 最多取最近 10 条，并按企业微信 text 消息 2048 字节上限裁剪
    $format = '· %s (%an)'
    $before = $env:BEFORE_COMMIT
    $sha = $env:GITHUB_SHA
    $lines = @()
    if ($before -match '^[0-9a-fA-F]{40}$' -and $before -notmatch '^0{40}$' -and $sha -match '^[0-9a-fA-F]{40}$') {
        $lines = @(& git -C $repoRoot log "$before..$sha" --no-merges --format=$format 2>$null)
        if ($LASTEXITCODE -ne 0) { $lines = @() }
    }
    if ($lines.Count -eq 0) {
        $lines = @(& git -C $repoRoot log -1 --format=$format 2>$null)
        if ($LASTEXITCODE -ne 0 -or $lines.Count -eq 0) {
            return @{ Lines = @('· 无法获取提交记录'); Total = 0 }
        }
    }
    $total = $lines.Count
    return @{ Lines = @($lines | Select-Object -First 10); Total = $total }
}

$headLines = @()
if ($Status -eq 'success') {
    $headLines += 'AnyVideo 发布成功'
} else {
    $headLines += 'AnyVideo 发布失败'
}
$headLines += "项目：$repo"
$headLines += "分支：$branch"
if ($Status -eq 'success' -and $tag) {
    $headLines += "版本：$tag"
    $headLines += "发布页：$server/$repo/releases/tag/$tag"
}
$headLines += '提交记录：'
$runUrl = if ($runId) { "$server/$repo/actions/runs/$runId" } else { "$server/$repo/actions" }
$tailLines = @("运行日志：$runUrl")

$commitInfo = Get-CommitInfo
$included = @($commitInfo.Lines)
$total = [int]$commitInfo.Total
if ($total -le 0) { $total = $included.Count }

function Build-Content {
    $all = @($headLines)
    $all += $included
    $omitted = $total - $included.Count
    if ($omitted -gt 0) {
        $all += "· 其余 $omitted 条未列出（共 $total 条）"
    }
    $all += $tailLines
    return ($all -join "`n")
}

$content = Build-Content
while ([System.Text.Encoding]::UTF8.GetByteCount($content) -gt 2048 -and $included.Count -gt 0) {
    $included = @($included | Select-Object -First ($included.Count - 1))
    $content = Build-Content
}
Write-Host $content

$payload = @{ msgtype = 'text'; text = @{ content = $content } } | ConvertTo-Json -Depth 4 -Compress
$payloadBytes = $utf8NoBom.GetBytes($payload)
try {
    $response = Invoke-RestMethod -Method Post -Uri $webhook -ContentType 'application/json; charset=utf-8' -Body $payloadBytes -TimeoutSec 30
    if ($null -ne $response -and $null -ne $response.errcode -and [int]$response.errcode -ne 0) {
        Write-Warning "企业微信通知发送失败：errcode=$($response.errcode)，errmsg=$($response.errmsg)"
    } else {
        Write-Host '企业微信通知已发送'
    }
} catch {
    Write-Warning "企业微信通知发送异常：$($_.Exception.Message)"
}
exit 0