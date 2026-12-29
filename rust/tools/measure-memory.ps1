param(
    [Parameter(Mandatory)][string]$ProcessName,
    [int]$Seconds = 60
)

# 交接文档 §13 的测量脚本：私有工作集 / 总工作集 / 私有提交 / 线程 / 句柄，每 100ms 采样。

$proc = Get-Process -Name $ProcessName -ErrorAction Stop | Select-Object -First 1
$name = $proc.ProcessName
$samples = @()
$deadline = (Get-Date).AddSeconds($Seconds)
while ((Get-Date) -lt $deadline) {
    $p = Get-Process -Id $proc.Id -ErrorAction SilentlyContinue
    if (-not $p) { break }
    $priv = (Get-Counter "\Process($name)\Working set - private" -ErrorAction SilentlyContinue).CounterSamples.CookedValue
    $samples += [pscustomobject]@{
        WS      = [math]::Round($p.WorkingSet64 / 1MB, 1)
        PrivWS  = [math]::Round($priv / 1MB, 1)
        PrivMB  = [math]::Round($p.PrivateMemorySize64 / 1MB, 1)
        Threads = $p.Threads.Count
        Handles = $p.HandleCount
    }
    Start-Sleep -Milliseconds 100
}
$samples | Measure-Object WS, PrivWS, PrivMB, Threads, Handles -Minimum -Maximum -Average |
    Format-Table Property, Minimum, Maximum, Average -AutoSize
