param([Parameter(Mandatory=$true)][int]$RouterPid)
$ErrorActionPreference='Stop'
Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class NemoryConsole {
 [DllImport("kernel32.dll", SetLastError=true)] public static extern bool FreeConsole();
 [DllImport("kernel32.dll", SetLastError=true)] public static extern bool AttachConsole(uint pid);
 [DllImport("kernel32.dll", SetLastError=true)] public static extern bool SetConsoleCtrlHandler(IntPtr handler, bool add);
 [DllImport("kernel32.dll", SetLastError=true)] public static extern bool GenerateConsoleCtrlEvent(uint evt, uint group);
}
"@
[NemoryConsole]::FreeConsole() | Out-Null
if (-not [NemoryConsole]::AttachConsole([uint32]$RouterPid)) {exit 1}
[NemoryConsole]::SetConsoleCtrlHandler([IntPtr]::Zero,$true) | Out-Null
if (-not [NemoryConsole]::GenerateConsoleCtrlEvent(0,0)) { [NemoryConsole]::FreeConsole() | Out-Null; exit 2 }
Start-Sleep -Milliseconds 500
[NemoryConsole]::FreeConsole() | Out-Null
