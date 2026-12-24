//! What the app itself costs: processor, memory and the graphics card's video encoder.

use replayed_capture::windows_list::usage_of_tree;
use serde::Serialize;
use std::time::Instant;
use windows::core::w;
use windows::Win32::System::Performance::*;

#[derive(Debug, Clone, Default, Serialize)]
pub struct Cost {
    /// Share of the whole processor, in percent, since the last reading.
    pub cpu: Option<f64>,
    pub memory_mb: f64,
    /// Share of the busiest video encoder, in percent. `None` where Windows does not report it.
    pub encoder: Option<f64>,
}

#[derive(Default)]
pub struct Meter {
    last: Option<(Instant, u64)>,
    gpu: Option<Gpu>,
    gpu_tried: bool,
}

struct Gpu {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
}

// SAFETY: PDH handles may be used from any thread; `Meter` is only used behind a mutex.
unsafe impl Send for Gpu {}

impl Drop for Gpu {
    fn drop(&mut self) {
        // SAFETY: opened in `open`, closed once.
        unsafe { PdhCloseQuery(self.query) };
    }
}

impl Gpu {
    fn open() -> Option<Self> {
        let mut gpu = Self { query: PDH_HQUERY::default(), counter: PDH_HCOUNTER::default() };
        // SAFETY: out-parameters owned by this function.
        unsafe {
            if PdhOpenQueryW(None, 0, &mut gpu.query) != 0 {
                std::mem::forget(gpu);
                return None;
            }
            let ok = PdhAddEnglishCounterW(gpu.query, w!("\\GPU Engine(*)\\Utilization Percentage"), 0, &mut gpu.counter) == 0;
            PdhCollectQueryData(gpu.query);
            ok.then_some(gpu)
        }
    }

    fn encoder(&self, pids: &[u32]) -> Option<f64> {
        let (mut size, mut count) = (0, 0);
        // SAFETY: the first call asks for the size; the second gets a buffer of that size,
        // aligned for the items at its start, which point to names inside the same buffer.
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, None);
            let mut buffer = vec![0u64; size as usize / 8 + 1];
            let items: *mut PDH_FMT_COUNTERVALUE_ITEM_W = buffer.as_mut_ptr().cast();
            if PdhGetFormattedCounterArrayW(self.counter, PDH_FMT_DOUBLE, &mut size, &mut count, Some(items)) != 0 {
                return None;
            }
            let mut busiest = 0.0f64;
            for item in std::slice::from_raw_parts(items, count as usize) {
                let name = item.szName.to_string().unwrap_or_default();
                // pid_1234_luid_..._engtype_VideoEncode; AMD calls it Video Codec.
                let ours = name.strip_prefix("pid_").and_then(|n| n.split('_').next()?.parse().ok()).is_some_and(|pid| pids.contains(&pid));
                let video = name.split("engtype_").nth(1).is_some_and(|e| e.starts_with("VideoEncode") || e.replace(' ', "").starts_with("VideoCodec"));
                if ours && video && item.FmtValue.CStatus == 0 {
                    busiest = busiest.max(item.FmtValue.Anonymous.doubleValue);
                }
            }
            Some(busiest)
        }
    }
}

impl Meter {
    pub fn read(&mut self) -> Cost {
        let Some(usage) = usage_of_tree(std::process::id()) else { return Cost::default() };
        let now = Instant::now();
        let cores = std::thread::available_parallelism().map_or(1, usize::from) as f64;
        // A helper that ended takes its past time with it: that reading is not a negative cost.
        let cpu = self.last.filter(|(_, was)| usage.cpu_100ns >= *was).map(|(at, was)| {
            (usage.cpu_100ns - was) as f64 / 1e7 / now.duration_since(at).as_secs_f64().max(0.01) / cores * 100.0
        });
        self.last = Some((now, usage.cpu_100ns));
        if !std::mem::replace(&mut self.gpu_tried, true) {
            self.gpu = Gpu::open();
        }
        Cost {
            cpu,
            memory_mb: usage.memory as f64 / 1_048_576.0,
            encoder: self.gpu.as_ref().and_then(|g| g.encoder(&usage.pids)),
        }
    }
}
