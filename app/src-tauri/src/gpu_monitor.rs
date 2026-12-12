use std::collections::HashMap;
use std::os::windows::ffi::OsStringExt;
use std::ffi::OsString;

use serde::{Deserialize, Serialize};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};

#[derive(Default, Deserialize)]
struct Counters {
    engines: Option<Vec<Engine>>,
    memory: Option<Vec<Memory>>,
    strata: Option<StrataCounter>,
}

#[derive(Deserialize)]
struct StrataCounter {
    resident: u64,
    gpu: Option<Vec<Memory>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct StrataProcessActivity {
    control_pid: u32,
    resident_bytes: u64,
    dedicated_bytes: Option<u64>,
}

#[derive(Serialize)]
pub(crate) struct GpuMonitoring {
    adapters: Vec<AdapterActivity>,
    strata: Option<StrataProcessActivity>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Engine {
    name: String,
    utilization_percentage: u64,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Memory {
    name: String,
    dedicated_usage: u64,
    shared_usage: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AdapterActivity {
    name: String,
    vendor: u32,
    percent: Option<u64>,
    dedicated_total_bytes: u64,
    dedicated_used_bytes: Option<u64>,
    shared_used_bytes: Option<u64>,
}

const READ_COUNTERS: &str = r#"
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$result = @{ engines = $null; memory = $null; strata = $null }
try {
  $result.engines = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -OperationTimeoutSec 3 -ErrorAction Stop | Select-Object Name,UtilizationPercentage)
} catch {}
try {
  $result.memory = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUAdapterMemory -OperationTimeoutSec 3 -ErrorAction Stop | Select-Object Name,DedicatedUsage,SharedUsage)
} catch {}
$controlId = $env:NMS_MONITOR_CONTROL_PID -as [uint32]
if ($controlId -gt 0 -and $env:NMS_MONITOR_STRATA_ROOT) {
  try {
    $parent = Get-Process -Id $controlId -ErrorAction Stop
    $prefix = $env:NMS_MONITOR_STRATA_ROOT.TrimEnd('\') + '\'
    if ($parent.ProcessName -eq 'python' -and $parent.Path -and $parent.Path.StartsWith($prefix, [StringComparison]::OrdinalIgnoreCase)) {
      $engines = @(Get-CimInstance Win32_Process -Filter "ParentProcessId=${controlId}" -OperationTimeoutSec 3 -ErrorAction Stop |
        Where-Object { $_.Name -in @('strata.exe','strata-q4-lite.exe') -and $_.ExecutablePath -and $_.ExecutablePath.StartsWith($prefix,[StringComparison]::OrdinalIgnoreCase) })
      if ($engines.Count -eq 1) {
        $engineId = $engines[0].ProcessId
        $engine = Get-Process -Id $engineId -ErrorAction Stop
        $result.strata = @{ resident = $engine.WorkingSet64; gpu = $null }
        try {
          $result.strata.gpu = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUProcessMemory -Filter "Name LIKE 'pid_${engineId}_%'" -OperationTimeoutSec 3 -ErrorAction Stop |
            Where-Object Name -Like "pid_${engineId}_*" | Select-Object Name,DedicatedUsage,SharedUsage)
        } catch {}
      }
    }
  } catch {}
}
$result | ConvertTo-Json -Depth 4 -Compress
"#;

fn load_counters(strata: Option<(&std::path::Path, u32)>) -> Counters {
    let mut command = super::background_command("powershell.exe");
    command.args(["-NoProfile", "-NonInteractive", "-Command", READ_COUNTERS]);
    command.env_remove("NMS_MONITOR_CONTROL_PID").env_remove("NMS_MONITOR_STRATA_ROOT");
    if let Some((root,pid)) = strata {
        command.env("NMS_MONITOR_CONTROL_PID",pid.to_string()).env("NMS_MONITOR_STRATA_ROOT",root);
    }
    let output = command.output();
    output
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| serde_json::from_slice(&output.stdout).ok())
        .unwrap_or_default()
}

fn load_adapter_activity(strata: Option<(&std::path::Path, u32)>) -> Result<GpuMonitoring, String> {
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory1() }.map_err(|error| error.to_string())?;
    let counters = load_counters(strata);
    // Windows exposes a counter per process and engine. Combine processes on the
    // same engine, then report the busiest engine on each adapter.
    let engines = counters.engines.as_ref().map(|rows| {
        let mut totals = HashMap::<String, u64>::new();
        for row in rows {
            if let Some(offset) = row.name.find("luid_") {
                let value = totals.entry(row.name[offset..].to_ascii_lowercase()).or_default();
                *value = value.saturating_add(row.utilization_percentage).min(100);
            }
        }
        totals
    });

    let mut activities = Vec::new();
    for index in 0.. {
        let Ok(adapter) = (unsafe { factory.EnumAdapters1(index) }) else {
            break;
        };
        let Ok(desc) = (unsafe { adapter.GetDesc1() }) else {
            continue;
        };
        if desc.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0 {
            continue;
        }
        let description = desc.Description.split(|value| *value == 0).next().unwrap_or_default();
        let name = OsString::from_wide(description).to_string_lossy().into_owned();
        let luid = format!(
            "luid_0x{:08x}_0x{:08x}_",
            desc.AdapterLuid.HighPart as u32, desc.AdapterLuid.LowPart
        );
        let memory = counters.memory.as_ref().and_then(|rows| {
            rows.iter().find(|row| row.name.get(..luid.len()).is_some_and(|prefix| prefix.eq_ignore_ascii_case(&luid)))
        });
        let percent = engines.as_ref().map(|totals| {
            totals
                .iter()
                .filter(|(name, _)| name.starts_with(&luid))
                .map(|(_, percent)| *percent)
                .max()
                .unwrap_or(0)
        });
        activities.push(AdapterActivity {
            name,
            vendor: desc.VendorId,
            percent,
            dedicated_total_bytes: desc.DedicatedVideoMemory as u64,
            dedicated_used_bytes: memory.map(|value| value.dedicated_usage),
            shared_used_bytes: memory.map(|value| value.shared_usage),
        });
    }
    let strata = strata.zip(counters.strata).map(|((_,control_pid), sample)| {
        let dedicated_bytes = sample.gpu.filter(|rows| !rows.is_empty()).map(|rows|
            rows.iter().fold(0_u64, |total, adapter| total.saturating_add(adapter.dedicated_usage)));
        StrataProcessActivity { control_pid, resident_bytes:sample.resident, dedicated_bytes }
    });
    Ok(GpuMonitoring { adapters:activities, strata })
}

#[tauri::command]
pub(crate) async fn gpu_adapters_activity(server_root: Option<String>, strata_control_pid: Option<u32>) -> Result<GpuMonitoring, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let root = server_root.zip(strata_control_pid).and_then(|(root,pid)|
            dunce::canonicalize(std::path::Path::new(&root).join("strata")).ok().map(|root|(root,pid)));
        load_adapter_activity(root.as_ref().map(|(root,pid)|(root.as_path(),*pid)))
    })
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "reads GPU telemetry from the local Windows PC"]
    fn live_adapter_activity() {
        let adapters = super::load_adapter_activity(None).unwrap().adapters;
        assert!(adapters.iter().any(|adapter| adapter.vendor == 0x10de
            && adapter.percent.is_some() && adapter.dedicated_used_bytes.is_some()));
        assert!(adapters.iter().any(|adapter| adapter.vendor == 0x1002
            && adapter.percent.is_some() && adapter.shared_used_bytes.is_some()));
        for adapter in adapters {
            println!("{}", serde_json::to_string(&adapter).unwrap());
        }
    }
}
