param(
    [Parameter(Mandatory)][string]$ServerRoot,
    [Parameter(Mandatory)][ValidateRange(1024,65535)][int]$Port
)

$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$headers = @{}
$keyFile = Join-Path $ServerRoot 'security/api-key.txt'
try {
    if (Test-Path -LiteralPath $keyFile) {
        $key = Get-Content -LiteralPath $keyFile |
            ForEach-Object { $_.Trim() } |
            Where-Object { $_ -match '^NMS-[a-fA-F0-9]{64}$' } |
            Select-Object -First 1
        if (!$key) {
            Write-Output 'Local API check failed: no valid NMS API key.'
            exit 1
        }
        $headers.Authorization = 'Bearer ' + $key
    }

    $result = Invoke-WebRequest -Uri "http://127.0.0.1:$Port/v1/models" -Headers $headers `
        -TimeoutSec 5 -MaximumRedirection 0 -NoProxy -SkipHttpErrorCheck -Verbose:$false -Debug:$false
    if ([int]$result.StatusCode -ne 200) {
        Write-Output "Local API check failed (HTTP $([int]$result.StatusCode))."
        exit 1
    }
    Write-Output 'Local API check passed (HTTP 200).'
} catch {
    # HTTP exceptions can include the request headers. Report a fixed diagnostic instead.
    Write-Output 'Local API check failed: could not read credentials or reach the local API.'
    exit 1
} finally {
    $headers.Clear()
    Remove-Variable key -ErrorAction SilentlyContinue
}
