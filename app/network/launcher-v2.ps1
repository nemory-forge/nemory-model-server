param([ValidateSet('menu','start','status','stop')][string]$Action='menu')
$ErrorActionPreference='Stop'
$root=$PSScriptRoot
$exe=Join-Path $root 'bin\llama-server.exe'
$preset=Join-Path $root 'config\models.ini'
$pidfile=Join-Path $root 'config\router.pid'
$stdout=Join-Path $root 'logs\router-out.log'
$stderr=Join-Path $root 'logs\router-error.log'
$networkFile=Join-Path $root 'config\api-network.json'
$net=Get-Content -LiteralPath $networkFile -Raw | ConvertFrom-Json
$uri='http://127.0.0.1:'+$net.internalPort
$node=Join-Path $root 'runtime\node.exe'
if (-not (Test-Path -LiteralPath $node -PathType Leaf)) {
 if (Test-Path -LiteralPath (Join-Path $root 'config\managed-runtime')) { throw 'Die mitgelieferte Node-Laufzeit fehlt.' }
 $node='C:\Program Files\nodejs\node.exe'
}
$httpsScript=Join-Path $root 'network-gateway.cjs'
$httpsPidFile=Join-Path $root 'config\https-proxy.pid'
$accessFile=Join-Path $root 'config\server-access.json'
$keyFile=Join-Path $root 'security\api-key.txt'
function Get-Access {
 $a=Get-Content -LiteralPath $accessFile -Raw | ConvertFrom-Json
 if ($a.apiKeyEnabled -isnot [bool]) { throw 'Ungueltige Zugangskonfiguration.' }
 return $a
}
function Get-ApiHeaders {
 $a=Get-Access
 if ($a.apiKeyEnabled) { return @{Authorization=('Bearer '+((Get-Content -LiteralPath $keyFile | Where-Object { $_.Trim() } | Select-Object -First 1).Trim()))} }
 return @{}
}
function Get-OwnedHttps {
 if (-not (Test-Path -LiteralPath $httpsPidFile)) { return $null }
 $id=0; if (-not [int]::TryParse((Get-Content -LiteralPath $httpsPidFile -Raw).Trim(),[ref]$id)) { return $null }
 $p=Get-CimInstance Win32_Process -Filter "ProcessId=$id" -ErrorAction SilentlyContinue
 if ($p -and $p.ExecutablePath -ieq $node -and $p.CommandLine -like ('*'+$httpsScript+'*')) { return $p }
 return $null
}
$env:LLAMA_CACHE=Join-Path $root 'cache'
function Get-OwnedRouter {
 if (-not (Test-Path -LiteralPath $pidfile)) { return $null }
 $id=0; if (-not [int]::TryParse((Get-Content -LiteralPath $pidfile -Raw).Trim(),[ref]$id)) { return $null }
 $p=Get-CimInstance Win32_Process -Filter "ProcessId=$id" -ErrorAction SilentlyContinue
 if ($p -and $p.ExecutablePath -ieq $exe -and $p.CommandLine -like '*--models-preset*') { return $p }
 return $null
}
function Get-Status {
 $p=Get-OwnedRouter
 $gateway=Get-OwnedHttps
 if (-not $p -and -not ($gateway -and $gateway.CommandLine -like '*--gpu-supervisor*')) { return 'GESTOPPT oder FEHLER - siehe Logs' }
 try {
  $modelsPath=if ($p) { '/models' } else { '/v1/models' }
  $r=Invoke-RestMethod -Uri "$uri$modelsPath" -Headers (Get-ApiHeaders) -TimeoutSec 2
  $entry=@($r.data | Where-Object {$_.status.value -eq 'loaded'}) | Select-Object -First 1
  if ($entry) { return "BEREIT - $($entry.id)" }
  $entry=@($r.data | Where-Object {$_.status.value -eq 'loading'}) | Select-Object -First 1
  if ($entry) { return "LAEDT - $($entry.id)" }
  $entry=@($r.data | Where-Object {$_.status.value -eq 'error'}) | Select-Object -First 1
  if ($entry) { return "FEHLER - $($entry.id); siehe logs\router-error.log" }
  return 'ROUTER BEREIT - Modellstatus noch nicht verfuegbar'
 } catch { return 'STARTET / FEHLER - Router noch nicht erreichbar; siehe Logs' }
}
function Start-Gateway([bool]$managedGpu) {
 $httpsOut=Join-Path $root 'logs\https-out.log'; $httpsErr=Join-Path $root 'logs\https-error.log'
 $args=@(('"'+$httpsScript+'"'),('"'+$networkFile+'"'),('"'+(Join-Path $root 'security')+'"'))
 if ($managedGpu) { $args+='--gpu-supervisor' }
 $proxy=Start-Process -FilePath $node -ArgumentList $args -WorkingDirectory $root -WindowStyle Hidden -RedirectStandardOutput $httpsOut -RedirectStandardError $httpsErr -PassThru
 Set-Content -LiteralPath $httpsPidFile -Value $proxy.Id -Encoding ascii
 return $proxy
}

function Stop-GpuGateway($gateway) {
 $proc=Get-Process -Id $gateway.ProcessId -ErrorAction SilentlyContinue
 if (!$proc) { return }
 $signal=Join-Path $root "config\gpu-stop-$($gateway.ProcessId)"
 Set-Content -LiteralPath $signal -Value 'stop' -Encoding ascii
 try {
  if (!$proc.WaitForExit(18000)) {
   & taskkill.exe /PID $gateway.ProcessId /T /F | Out-Null
   if (!$proc.WaitForExit(5000)) { throw 'Modellserver konnte nicht beendet werden.' }
  }
 } finally {
  if (Test-Path -LiteralPath $signal) { Remove-Item -LiteralPath $signal -Force }
 }
 if (Test-Path -LiteralPath $httpsPidFile) { Remove-Item -LiteralPath $httpsPidFile -Force }
}

function Archive-Logs {
 $previousLogs=@('router-out.log','router-error.log','router-gpu-1-out.log','router-gpu-1-error.log','router-gpu-2-out.log','router-gpu-2-error.log','https-out.log','https-error.log') | ForEach-Object { Join-Path $root ('logs\'+$_) } | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf }
 if ($previousLogs) {
  $archive=Join-Path $root ('logs\archive\'+(Get-Date -Format 'yyyyMMdd-HHmmss-fff')+'-'+[guid]::NewGuid().ToString('N').Substring(0,8))
  New-Item -ItemType Directory -Path $archive -Force | Out-Null
  foreach ($logFile in $previousLogs) { Move-Item -LiteralPath $logFile -Destination $archive -ErrorAction Stop }
 }
}

function Start-Router {
 $mutex=[Threading.Mutex]::new($false,'Local\NemoryLlamaRouterStart11111')
 if (-not $mutex.WaitOne(5000)) { throw 'Ein Startvorgang laeuft bereits.' }
 try {
  if ((Get-OwnedRouter) -or (Get-OwnedHttps)) { Write-Host 'Server laeuft bereits.'; return }
  $managedGpu=$false
  $gpuConfig=Join-Path $root 'config\gpu-runtime.json'
  if (Test-Path -LiteralPath $gpuConfig -PathType Leaf) {
   $gpuSettings=Get-Content -LiteralPath $gpuConfig -Raw -Encoding UTF8 | ConvertFrom-Json
   if ($null -eq $gpuSettings.workers) { throw 'Ungültige GPU-Konfiguration.' }
   $managedGpu=@($gpuSettings.workers).Count -gt 0
  }
  if (-not $managedGpu -and -not (Test-Path -LiteralPath $exe)) { throw "Serverdatei fehlt: $exe" }
  if (-not (Test-Path -LiteralPath $preset -PathType Leaf)) { throw "Modellkonfiguration fehlt: $preset" }
  if (-not (Test-Path -LiteralPath $node) -or -not (Test-Path -LiteralPath $httpsScript)) { throw 'HTTPS-Komponente fehlt.' }
  $access=Get-Access
  if ($access.apiKeyEnabled -and -not (Test-Path -LiteralPath $keyFile)) { throw 'API-Schluesseldatei fehlt.' }
  if ($net.localEnabled -or $net.lanEnabled) {
   foreach ($portToCheck in @([int]$net.httpPort,[int]$net.httpsPort)) {
    $listener=Get-NetTCPConnection -State Listen -LocalPort $portToCheck -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($listener) { $owner=Get-CimInstance Win32_Process -Filter "ProcessId=$($listener.OwningProcess)"; throw "Port $portToCheck ist belegt: PID $($listener.OwningProcess), $($owner.Name)." }
   }
  }
  $bindHost='127.0.0.1'
  if ($net.internalPort -lt 1024 -or $net.internalPort -gt 65535 -or $net.httpPort -eq $net.httpsPort -or $net.httpPort -eq $net.internalPort -or $net.httpsPort -eq $net.internalPort) {throw 'Ungueltige Porteinstellungen.'}
  $internalListener=Get-NetTCPConnection -State Listen -LocalPort $net.internalPort -ErrorAction SilentlyContinue | Select-Object -First 1
  if ($internalListener) {throw "Interner Port $($net.internalPort) ist belegt."}
  if ($net.lanEnabled) {
   $private=Get-NetFirewallProfile -Name Private
   if (-not $private.Enabled) {throw 'Die Windows-Firewall fuer private Netzwerke ist nicht aktiv.'}
   foreach($def in @(@{Name='NemoryModelServer-Gateway-HTTP';Port=$net.httpPort},@{Name='NemoryModelServer-Gateway-HTTPS';Port=$net.httpsPort})) {
    $ruleName=$def.Name+'-'+$net.lanAddress.Replace('.','-')+'-'+$def.Port; $r=Get-NetFirewallRule -Name $ruleName -ErrorAction SilentlyContinue | Select-Object -First 1
    if (-not $r) {throw 'Firewall-Freigabe fuer den Netzwerkzugriff fehlt.'}
    $fp=$r | Get-NetFirewallPortFilter; $fa=$r | Get-NetFirewallAddressFilter; $fapp=$r | Get-NetFirewallApplicationFilter
    if ($r.Enabled -ne 'True' -or $r.Direction -ne 'Inbound' -or $r.Action -ne 'Allow' -or $r.Profile.ToString() -notmatch 'Private' -or $fp.Protocol -ne 'TCP' -or $fp.LocalPort -ne "$($def.Port)" -or $fa.LocalAddress -ne $net.lanAddress -or $fa.RemoteAddress -ne 'LocalSubnet' -or $fapp.Program -ine $node) {throw 'Firewall-Freigabe stimmt nicht mit den Netzwerkeinstellungen ueberein.'}
   }
  }
  $public=Join-Path $root 'public'
  if (-not (Test-Path -LiteralPath $public)) { New-Item -ItemType Directory -Path $public -Force | Out-Null }
  Archive-Logs
  if ($managedGpu) {
   $proxy=Start-Gateway $true
   try {
    for ($attempt=0; $attempt -lt 160; $attempt++) {
     if ($proxy.HasExited) { throw "GPU-Modellserver beendet (Code $($proxy.ExitCode)); Log: logs\https-error.log" }
     $ownedListener=Get-NetTCPConnection -State Listen -LocalPort $net.internalPort -OwningProcess $proxy.Id -ErrorAction SilentlyContinue
     if ($ownedListener) {
      try {
       $health=Invoke-RestMethod -Uri "$uri/health" -Headers (Get-ApiHeaders) -TimeoutSec 2
       if ($health.status -eq 'ok') { Write-Host 'GPU-Modellserver gestartet.'; return }
      } catch {}
     }
     Start-Sleep -Milliseconds 250
    }
    throw 'GPU-Modellserver meldet keine Betriebsbereitschaft. Bitte die GPU-Logs prüfen.'
   } catch {
    $owned=Get-OwnedHttps
    if ($owned -and $owned.ProcessId -eq $proxy.Id) { Stop-GpuGateway $owned }
    throw
   }
  }
  $versionStart=[System.Diagnostics.ProcessStartInfo]::new()
  $versionStart.FileName=$exe
  $versionStart.Arguments='--version'
  $versionStart.UseShellExecute=$false
  $versionStart.CreateNoWindow=$true
  $versionStart.RedirectStandardOutput=$true
  $versionStart.RedirectStandardError=$true
  $versionProcess=[System.Diagnostics.Process]::Start($versionStart)
  try {
   $versionOutput=$versionProcess.StandardOutput.ReadToEnd()+$versionProcess.StandardError.ReadToEnd()
   $versionProcess.WaitForExit()
   if ($versionProcess.ExitCode -ne 0) { throw "Versionsabfrage fehlgeschlagen (Code $($versionProcess.ExitCode))." }
  } finally { $versionProcess.Dispose() }
  $versionMatch=[regex]::Match($versionOutput,'version:\s*(\S+)\s+\(build\s+(\d+),\s+commit\s+([^)]+)\)')
  if (-not $versionMatch.Success) { throw 'Versionsinformationen von llama-server.exe konnten nicht gelesen werden.' }
  $info=[ordered]@{name='Nemory Model Server';software='llama.cpp llama-server';version=$versionMatch.Groups[1].Value;build=('b'+$versionMatch.Groups[2].Value);commit=$versionMatch.Groups[3].Value;platform='Windows x64 / NVIDIA CUDA 12.4';api='OpenAI-kompatibel';api_base='/v1';health='/health';models='/v1/models';model_details='/props?model=<modell-id>';source='https://github.com/ggml-org/llama.cpp'}
  $info['api_key_required']=$access.apiKeyEnabled
  $info['https_port']=[int]$net.httpsPort
  $infoJson=$info | ConvertTo-Json
  [IO.File]::WriteAllText((Join-Path $public 'server-info.json'),$infoJson,[Text.UTF8Encoding]::new($false))
  $idleSeconds=0
  $startupError=''
  $behaviorFile=Join-Path $root 'config\model-lifecycle.json'
  if (Test-Path -LiteralPath $behaviorFile -PathType Leaf) {
   $startupScript=Join-Path $root 'model-startup.cjs'
   if (-not (Test-Path -LiteralPath $startupScript -PathType Leaf)) { throw 'Modellstart-Komponente fehlt.' }
   $lastModelFile=Join-Path $root 'config\last-model.json'
   $startupProcessInfo=[System.Diagnostics.ProcessStartInfo]::new()
   $startupProcessInfo.FileName=$node
   $startupProcessInfo.Arguments=('"{0}" "{1}" "{2}" "{3}"' -f $startupScript,$preset,$behaviorFile,$lastModelFile)
   $startupProcessInfo.UseShellExecute=$false
   $startupProcessInfo.CreateNoWindow=$true
   $startupProcessInfo.RedirectStandardOutput=$true
   $startupProcessInfo.RedirectStandardError=$true
   $startupProcess=[System.Diagnostics.Process]::Start($startupProcessInfo)
   try {
    $startupOutput=$startupProcess.StandardOutput.ReadToEnd()
    $startupError=$startupProcess.StandardError.ReadToEnd()
    $startupProcess.WaitForExit()
    if ($startupProcess.ExitCode -ne 0) { throw "Modellstarteinstellungen konnten nicht übernommen werden: $startupError" }
    if (-not [int]::TryParse($startupOutput.Trim(),[ref]$idleSeconds) -or $idleSeconds -notin @(0,300,900,1800,3600,7200)) { throw 'Ungültige Ruhezeit in den Modelleinstellungen.' }
   } finally { $startupProcess.Dispose() }
  }
  $serverArgs=@('--host',$bindHost,'--port',([string]$net.internalPort),'--models-preset',('"'+$preset+'"'),'--models-max','1','--verbosity','4','--path',('"'+$public+'"'),'--cors-origins','http://127.0.0.1:11111')
  if ($idleSeconds -gt 0) { $serverArgs+=@('--metrics','--sleep-idle-seconds',([string]$idleSeconds)) }
  if ($access.apiKeyEnabled) { $serverArgs+=@('--api-key-file',('"'+$keyFile+'"')) }

  $proc=Start-Process -FilePath $exe -ArgumentList $serverArgs -WorkingDirectory $root -WindowStyle Hidden -RedirectStandardOutput $stdout -RedirectStandardError $stderr -PassThru
  Set-Content -LiteralPath $pidfile -Value $proc.Id -Encoding ascii
  Start-Sleep -Milliseconds 800
  if ($proc.HasExited) { throw "Server sofort beendet (Code $($proc.ExitCode)); Logs: $stderr" }
  if ($startupError.Trim()) {
   [IO.File]::WriteAllText((Join-Path $root 'logs/startup-memory.log'),$startupError.Trim(),[Text.UTF8Encoding]::new($false))
  } elseif (Test-Path -LiteralPath (Join-Path $root 'logs/startup-memory.log')) {
   Remove-Item -LiteralPath (Join-Path $root 'logs/startup-memory.log') -ErrorAction SilentlyContinue
  }
  try {
   $proxy=Start-Gateway $false
   Start-Sleep -Milliseconds 600
   if ($proxy.HasExited) { throw "HTTPS-Komponente beendet (Code $($proxy.ExitCode)); Log: logs\https-error.log" }
  } catch { Stop-Router; throw }
  $keyStatus=if ($access.apiKeyEnabled) {'aktiv'} else {'aus'}
  Write-Host "Server gestartet. Lokal: $($net.localEnabled); Netzwerk: $($net.lanEnabled); HTTP: $($net.httpPort); HTTPS: $($net.httpsPort); API-Schluessel: $keyStatus."

 } finally { $mutex.ReleaseMutex(); $mutex.Dispose() }
}
function Stop-Router {
 $httpsProc=Get-OwnedHttps
 if ($httpsProc -and $httpsProc.CommandLine -like '*--gpu-supervisor*') { Stop-GpuGateway $httpsProc; Write-Host 'Server beendet.'; return }
 if ($httpsProc) {
  $discoveryPath=Join-Path $root 'runtime\nms-mdns.exe'
  $discovery=@(Get-CimInstance Win32_Process -Filter "ParentProcessId = $($httpsProc.ProcessId) AND Name = 'nms-mdns.exe'" -ErrorAction SilentlyContinue |
   Where-Object ExecutablePath -ieq $discoveryPath | ForEach-Object {Get-Process -Id $_.ProcessId -ErrorAction SilentlyContinue})
  Stop-Process -Id $httpsProc.ProcessId -ErrorAction Stop
  foreach ($process in $discovery) {
   if (-not $process.WaitForExit(7000)) {Write-Warning 'Die mDNS-Abmeldung konnte nicht bestaetigt werden.'}
  }
  if (Test-Path -LiteralPath $httpsPidFile) { Remove-Item -LiteralPath $httpsPidFile -Force }
 }
 $p=Get-OwnedRouter
 if (-not $p) { Write-Host 'Kein eigener Router aktiv.'; return }
 try {
  $models=Invoke-RestMethod -Uri "$uri/models" -Headers (Get-ApiHeaders) -TimeoutSec 5
  $startupScript=Join-Path $root 'model-startup.cjs'
  $lastEntries=@($models.data | Where-Object {$_.status.value -in @('loaded','sleeping')})
  if ($lastEntries.Count -eq 1 -and (Test-Path -LiteralPath $startupScript -PathType Leaf)) {
   try {
    $remember=[System.Diagnostics.ProcessStartInfo]::new()
    $remember.FileName=$node
    $remember.Arguments=('"{0}" --remember "{1}"' -f $startupScript,(Join-Path $root 'config'))
    $remember.UseShellExecute=$false
    $remember.CreateNoWindow=$true
    $remember.RedirectStandardOutput=$true
    $remember.RedirectStandardError=$true
    $remember.EnvironmentVariables['NMS_LAST_MODEL']=[string]$lastEntries[0].id
    $rememberProcess=[System.Diagnostics.Process]::Start($remember)
    try {$null=$rememberProcess.StandardOutput.ReadToEnd();$null=$rememberProcess.StandardError.ReadToEnd();$rememberProcess.WaitForExit();if($rememberProcess.ExitCode -ne 0){Write-Warning 'Das letzte Modell konnte nicht gespeichert werden.'}} finally {$rememberProcess.Dispose()}
   } catch {Write-Warning 'Das letzte Modell konnte nicht gespeichert werden.'}
  }
  foreach($entry in @($models.data | Where-Object {$_.status.value -in @('loaded','loading','sleeping')})) {
   $body=@{model=$entry.id} | ConvertTo-Json -Compress
   Invoke-RestMethod -Method Post -Uri "$uri/models/unload" -ContentType 'application/json' -Body $body -Headers (Get-ApiHeaders) -TimeoutSec 20 | Out-Null
  }
 } catch { Write-Host 'Modell konnte nicht regulaer entladen werden.' }
 $proc=Get-Process -Id $p.ProcessId -ErrorAction SilentlyContinue
 if ($proc) {
  $helper=Join-Path $root 'config\stop-console.ps1'
  $helperArgs=@('-NoLogo','-NoProfile','-ExecutionPolicy','Bypass','-File',('"'+$helper+'"'),'-RouterPid',"$($p.ProcessId)")
  Start-Process -FilePath "$env:SystemRoot\System32\WindowsPowerShell\v1.0\powershell.exe" -ArgumentList $helperArgs -Wait -WindowStyle Hidden | Out-Null
  if (-not $proc.WaitForExit(10000)) { Write-Host 'Router beendet sich nicht selbst; Prozessbaum wird geschlossen.'; & taskkill.exe /PID $p.ProcessId /T /F | Out-Null }
 }
 if (Test-Path -LiteralPath $pidfile) { Remove-Item -LiteralPath $pidfile -Force }
 Write-Host 'Server beendet.'
}
try {
 switch ($Action) {
  'start' {Start-Router; Get-Status; exit}
  'status' {Get-Status; exit}
  'stop' {Stop-Router; exit}
  'menu' {
   Start-Router
   do {
    Write-Host ''; Write-Host ('Status: '+(Get-Status)); $a=Get-Access; Write-Host ('API-Schluessel aktiv: '+$a.apiKeyEnabled); if(Get-OwnedHttps){Write-Host "Gateway: HTTP $($net.httpPort), HTTPS $($net.httpsPort)"}else{Write-Host 'Gateway: NICHT aktiv'}; Write-Host "Logs: $stderr und $stdout"; $owned=Get-OwnedRouter; Write-Host "Lokal: $($net.localEnabled); Netzwerk: $($net.lanEnabled); Adresse: $($net.lanAddress)"
    $choice=Read-Host '[A]ktualisieren, [S]erver stoppen, [F]enster schliessen'
    if ($choice -match '^[Ss]') {Stop-Router; break}
   } while ($choice -notmatch '^[Ff]')
  }
 }
} catch { Write-Host "FEHLER: $($_.Exception.Message)" -ForegroundColor Red; Write-Host "Logs: $stderr und $stdout"; if ($Action -eq 'menu') {Read-Host 'Enter zum Schliessen' | Out-Null}; exit 1 }
