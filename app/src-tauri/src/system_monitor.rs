use crate::storage;
use serde::Serialize;
use std::{
    path::Path,
    ptr,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use windows_sys::Win32::System::{
    Performance::{
        PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE, PDH_FMT_DOUBLE,
        PDH_HCOUNTER, PDH_HQUERY, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
        PdhGetFormattedCounterValue, PdhOpenQueryW,
    },
    SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX},
};

#[derive(Clone, Default)]
pub(crate) struct SystemMonitor(Arc<Mutex<Option<Counters>>>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SystemActivity {
    cpu_percent: Option<f64>,
    memory: Option<Capacity>,
    disk: Option<DiskActivity>,
}

#[derive(Serialize)]
struct Capacity {
    available: u64,
    total: u64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DiskActivity {
    drive: Option<String>,
    #[serde(flatten)]
    capacity: Capacity,
    read_bytes_per_second: Option<f64>,
}

struct Counters {
    query: PDH_HQUERY,
    cpu: Option<PDH_HCOUNTER>,
    read: Option<PDH_HCOUNTER>,
    drive: Option<String>,
    last_sample: Option<Instant>,
}

// PDH handles are process-wide. The monitor mutex serializes all access,
// including closing the query, which owns both counters.
unsafe impl Send for Counters {}

impl Drop for Counters {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

impl Counters {
    fn open(drive: Option<&str>) -> Option<Self> {
        let mut query = ptr::null_mut();
        if unsafe { PdhOpenQueryW(ptr::null(), 0, &mut query) } != 0 {
            return None;
        }
        let add = |path: &str| {
            let path: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
            let mut handle = ptr::null_mut();
            (unsafe { PdhAddEnglishCounterW(query, path.as_ptr(), 0, &mut handle) } == 0)
                .then_some(handle)
        };
        Some(Self {
            query,
            cpu: add(r"\Processor Information(_Total)\% Processor Time")
                .or_else(|| add(r"\Processor(_Total)\% Processor Time")),
            read: drive
                .and_then(|drive| add(&format!(r"\LogicalDisk({drive})\Disk Read Bytes/sec"))),
            drive: drive.map(str::to_owned),
            last_sample: None,
        })
    }

    fn value(counter: PDH_HCOUNTER) -> Option<f64> {
        let mut value = PDH_FMT_COUNTERVALUE::default();
        let status = unsafe {
            PdhGetFormattedCounterValue(counter, PDH_FMT_DOUBLE, ptr::null_mut(), &mut value)
        };
        if status != 0 || !matches!(value.CStatus, PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA) {
            return None;
        }
        let number = unsafe { value.Anonymous.doubleValue };
        (number.is_finite() && number >= 0.0).then_some(number)
    }

    fn sample(&mut self) -> (Option<f64>, Option<f64>) {
        let now = Instant::now();
        let elapsed = self.last_sample.map(|last| now.duration_since(last));
        if elapsed.is_some_and(|elapsed| elapsed < Duration::from_millis(500)) {
            return (None, None);
        }
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            self.last_sample = None;
            return (None, None);
        }
        self.last_sample = Some(now);
        // Rate counters need two samples. Missing readings stay distinct from zero.
        if elapsed.is_none_or(|elapsed| elapsed > Duration::from_secs(15)) {
            return (None, None);
        }
        (
            self.cpu.and_then(Self::value).map(|cpu| cpu.min(100.0)),
            self.read.and_then(Self::value),
        )
    }
}

fn memory() -> Option<Capacity> {
    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0 && status.ullTotalPhys > 0).then_some(
        Capacity {
            available: status.ullAvailPhys.min(status.ullTotalPhys),
            total: status.ullTotalPhys,
        },
    )
}

fn drive_letter(volume: &str) -> Option<String> {
    let root = volume
        .strip_prefix(r"\\?\")
        .unwrap_or(volume)
        .trim_end_matches('\\');
    let bytes = root.as_bytes();
    (bytes.len() == 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':')
        .then(|| root.to_ascii_uppercase())
}

impl SystemMonitor {
    fn measure(&self, model_root: Option<&Path>) -> SystemActivity {
        let mut disk = model_root.and_then(|root| {
            let path = dunce::canonicalize(root).ok()?;
            if !path.is_dir() {
                return None;
            }
            let (available, total) = storage::free_space(&path).ok()?;
            let drive = storage::volume_path(&path)
                .ok()
                .and_then(|path| drive_letter(&path));
            Some(DiskActivity {
                drive,
                capacity: Capacity { available, total },
                read_bytes_per_second: None,
            })
        });
        let drive = disk.as_ref().and_then(|disk| disk.drive.as_deref());
        let (cpu_percent, read_rate) = self.0.lock().map_or((None, None), |mut counters| {
            if counters
                .as_ref()
                .is_none_or(|current| current.drive.as_deref() != drive)
            {
                *counters = Counters::open(drive);
            }
            counters.as_mut().map_or((None, None), Counters::sample)
        });
        if let Some(disk) = &mut disk {
            disk.read_bytes_per_second = read_rate;
        }
        SystemActivity {
            cpu_percent,
            memory: memory(),
            disk,
        }
    }
}

#[tauri::command]
pub(crate) async fn system_activity(
    model_root: Option<String>,
    monitor: tauri::State<'_, SystemMonitor>,
) -> Result<SystemActivity, String> {
    let monitor = monitor.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        monitor.measure(model_root.as_deref().map(Path::new))
    })
    .await
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn disk_rate_is_scoped_to_drive_letter_volumes() {
        assert_eq!(drive_letter(r"d:\"), Some("D:".into()));
        assert_eq!(drive_letter(r"\\?\E:\"), Some("E:".into()));
        assert_eq!(drive_letter(r"\\server\share\"), None);
        assert_eq!(drive_letter(r"C:\MountedVolume\"), None);
    }

    #[test]
    #[ignore = "reads real Windows performance counters and requires a local disk"]
    fn measures_live_windows_system_activity() {
        let monitor = SystemMonitor::default();
        let directory = std::env::temp_dir();
        let first = monitor.measure(Some(&directory));
        assert!(first.cpu_percent.is_none());
        assert!(first.disk.unwrap().read_bytes_per_second.is_none());
        std::thread::sleep(std::time::Duration::from_millis(1150));
        let sample = monitor.measure(Some(&directory));
        assert!((0.0..=100.0).contains(&sample.cpu_percent.unwrap()));
        let memory = sample.memory.unwrap();
        assert!(memory.total > 0 && memory.available <= memory.total);
        let disk = sample.disk.unwrap();
        assert!(disk.drive.is_some() && disk.capacity.total > 0);
        assert!(disk.read_bytes_per_second.unwrap() >= 0.0);
    }
}
