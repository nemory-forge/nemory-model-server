use std::collections::HashMap;
use std::os::windows::ffi::OsStringExt;
use std::ffi::OsString;

use serde::{Deserialize, Serialize};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIFactory1, DXGI_ADAPTER_FLAG_SOFTWARE};

#[derive(Default, Deserialize)]
struct Counters {
    engines: Option<Vec<Engine>>,
    memory: Option<Vec<Memory>>,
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
$result = @{ engines = $null; memory = $null }
try {
  $result.engines = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -OperationTimeoutSec 3 -ErrorAction Stop | Select-Object Name,UtilizationPercentage)
} catch {}
try {
  $result.memory = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUAdapterMemory -OperationTimeoutSec 3 -ErrorAction Stop | Select-Object Name,DedicatedUsage,SharedUsage)
} catch {}
$result | ConvertTo-Json -Depth 3 -Compress
"#;

fn load_counters() -> Counters {
    let output = super::background_command("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", READ_COUNTERS])
        .output();
    output
        .ok()
        .filter(|output| output.status.success())
        .and_then(|output| serde_json::from_slice(&output.stdout).ok())
        .unwrap_or_default()
}

fn load_adapter_activity() -> Result<Vec<AdapterActivity>, String> {
    let factory: IDXGIFactory1 =
        unsafe { CreateDXGIFactory1() }.map_err(|error| error.to_string())?;
    let counters = load_counters();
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
    Ok(activities)
}

#[tauri::command]
pub(crate) async fn gpu_adapters_activity() -> Result<Vec<AdapterActivity>, String> {
    tauri::async_runtime::spawn_blocking(load_adapter_activity)
        .await
        .map_err(|error| error.to_string())?
}

#[cfg(test)]
mod tests {
    #[test]
    #[ignore = "reads GPU telemetry from the local Windows PC"]
    fn live_adapter_activity() {
        let adapters = super::load_adapter_activity().unwrap();
        assert!(adapters.iter().any(|adapter| adapter.vendor == 0x10de
            && adapter.percent.is_some() && adapter.dedicated_used_bytes.is_some()));
        assert!(adapters.iter().any(|adapter| adapter.vendor == 0x1002
            && adapter.percent.is_some() && adapter.shared_used_bytes.is_some()));
        for adapter in adapters {
            println!("{}", serde_json::to_string(&adapter).unwrap());
        }
    }
}
