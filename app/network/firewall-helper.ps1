param(
 [Parameter(Mandatory=$true)][string]$LanAddress,
 [Parameter(Mandatory=$true)][ValidateRange(1024,65535)][int]$HttpPort,
 [Parameter(Mandatory=$true)][ValidateRange(1024,65535)][int]$HttpsPort,
 [switch]$Preview,
 [switch]$Check
)
$ErrorActionPreference='Stop'
$address=$null
if (-not [Net.IPAddress]::TryParse($LanAddress,[ref]$address) -or $address.AddressFamily -ne [Net.Sockets.AddressFamily]::InterNetwork -or [Net.IPAddress]::IsLoopback($address) -or $LanAddress -eq '0.0.0.0') { throw 'Die Netzwerkadresse muss eine konkrete lokale IPv4-Adresse sein.' }
if ($HttpPort -eq $HttpsPort) { throw 'HTTP und HTTPS brauchen verschiedene Ports.' }
if (-not (Get-NetIPAddress -AddressFamily IPv4 -IPAddress $LanAddress -ErrorAction SilentlyContinue)) { throw 'Die Netzwerkadresse gehoert nicht zu diesem PC.' }
$root=Split-Path -Parent $PSScriptRoot
$node=Join-Path $root 'runtime\node.exe'
if (-not (Test-Path -LiteralPath $node -PathType Leaf)) {
 if (Test-Path -LiteralPath (Join-Path $root 'config\managed-runtime')) { throw 'Die mitgelieferte Node-Laufzeit fehlt.' }
 $node='C:\Program Files\nodejs\node.exe'
}
if (-not (Test-Path -LiteralPath $node -PathType Leaf)) { throw 'Die Netzwerkkomponente wurde nicht gefunden.' }
$defs=@(
 @{Name='NemoryModelServer-Gateway-HTTP';DisplayName='Nemory Model Server (HTTP, privates Netzwerk)';Port=$HttpPort;Protocol='TCP';Program=$node;Addresses=@($LanAddress)},
 @{Name='NemoryModelServer-Gateway-HTTPS';DisplayName='Nemory Model Server (HTTPS, privates Netzwerk)';Port=$HttpsPort;Protocol='TCP';Program=$node;Addresses=@($LanAddress)}
)
$mdns=Join-Path $root 'runtime\nms-mdns.exe'
if (Test-Path -LiteralPath $mdns -PathType Leaf) {
 $defs+=@{Name='NemoryModelServer-Gateway-mDNS';DisplayName='Nemory Model Server (mDNS, privates Netzwerk)';Port=5353;Protocol='UDP';Program=$mdns;Addresses=@($LanAddress,'224.0.0.251')}
}
$keep=@()
foreach($def in $defs) {
 $def.Name += '-' + $LanAddress.Replace('.','-') + '-' + $def.Port
 $keep+=$def.Name
 $existing=Get-NetFirewallRule -Name $def.Name -ErrorAction SilentlyContinue
 if ($existing) {
  $existingApp=$existing | Get-NetFirewallApplicationFilter
  if ($existing.Group -ne 'Nemory Model Server' -or $existingApp.Program -ine $def.Program) {
   throw "Firewall-Regel $($def.Name) gehoert nicht zu dieser Servereinrichtung."
  }
 }
 if ($Check) {
  if (-not $existing) {throw 'Benötigte Firewall-Regel fehlt.'}
  $port=$existing | Get-NetFirewallPortFilter; $addr=$existing | Get-NetFirewallAddressFilter; $app=$existing | Get-NetFirewallApplicationFilter
  $addressesMatch=-not (Compare-Object -ReferenceObject @($def.Addresses) -DifferenceObject @($addr.LocalAddress))
  if ($existing.Enabled -ne 'True' -or $existing.Direction -ne 'Inbound' -or $existing.Action -ne 'Allow' -or $existing.Profile.ToString() -notmatch 'Private' -or $port.Protocol -ne $def.Protocol -or $port.LocalPort -ne "$($def.Port)" -or -not $addressesMatch -or $addr.RemoteAddress -ne 'LocalSubnet' -or $app.Program -ine $def.Program) {throw 'Firewall-Regel stimmt nicht mit den Einstellungen ueberein.'}
  continue
 }
 if ($Preview) { Write-Output ("{0}: {1} Port {2}, {3}, privates Profil, LocalSubnet" -f $def.Name,($def.Addresses -join ','),$def.Port,$def.Protocol); continue }
 $params=@{Name=$def.Name;Enabled='True';Direction='Inbound';Action='Allow';Profile='Private';Protocol=$def.Protocol;LocalPort=$def.Port;LocalAddress=$def.Addresses;RemoteAddress='LocalSubnet';Program=$def.Program;ErrorAction='Stop'}
 if($existing) {Set-NetFirewallRule @params | Out-Null} else {New-NetFirewallRule @params -DisplayName $def.DisplayName -Group 'Nemory Model Server' | Out-Null}
}
if (-not $Preview -and -not $Check) {
 $managed=Get-NetFirewallRule -Group 'Nemory Model Server' -ErrorAction SilentlyContinue
 foreach($rule in $managed) {
  if ($rule.Name -like 'NemoryModelServer-Gateway-*' -and $rule.Name -notin $keep) {
   $program=($rule | Get-NetFirewallApplicationFilter).Program
   if ($program -iin @($node,$mdns)) { Remove-NetFirewallRule -Name $rule.Name -ErrorAction Stop }
  }
 }
}
