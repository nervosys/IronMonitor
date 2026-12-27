//! System state extraction for AI agent context
//!
//! This module extracts relevant system state from the hardware monitor
//! to provide context for agent responses.

use crate::error::Result;
use crate::gpu::GpuInfo;
use crate::UnifiedMonitor;
use serde::{Deserialize, Serialize};

use super::Query;

/// GPU temperature at or above which ironmon calls a device hot, in Celsius.
///
/// Consumer GPUs run in the 70–85 °C band under sustained load by design, so this is
/// deliberately well above "warm". It is stated in the agent context because a model
/// given a bare temperature invents its own threshold: asked "is anything
/// overheating?" against a 3090 Ti at 52 °C, one answered yes, calling it "above the
/// typical operating threshold".
pub const GPU_TEMP_HOT_C: u32 = 80;

/// GPU temperature at or above which ironmon calls a device critical, in Celsius.
pub const GPU_TEMP_CRITICAL_C: u32 = 90;

/// Condensed CPU state for agent context
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CpuState {
    /// CPU model name, or `None` where it was not read.
    pub name: Option<String>,
    /// Physical cores, or `None` where the platform reported no count
    /// distinct from the logical one.
    ///
    /// **This is the context the model actually receives**, built by
    /// `SystemState::to_context_string` and handed over in
    /// `agent::engine::generate_response`. It was documented "Number of
    /// physical cores" and filled with `stats.cores.len()` -- one entry per
    /// *logical* processor -- on every platform, beside `threads` taking the
    /// same value. So the model was told a 12-core, 24-thread CPU had 24
    /// cores. See `cpu_microarch::cpu_identity`.
    pub cores: Option<usize>,
    /// Logical processors (hardware threads).
    pub threads: usize,
    /// Overall CPU utilisation (0-100%), or `None` where it was not read.
    ///
    /// macOS set this to `0.0` under the comment "Would need IOKit for real
    /// value" -- so the model was told a Mac's CPU was idle.
    pub utilization: Option<f32>,
    /// CPU temperature (Celsius) if available
    pub temperature_c: Option<f32>,
    /// Current frequency (MHz) if available
    pub frequency_mhz: Option<u64>,
    /// Per-core utilization, `None` for a core whose idle time was not read.
    ///
    /// Was `Vec<f32>`, filled with `100.0 - c.idle.unwrap_or(100.0)` -- so an
    /// unread core arrived as a measured 0% busy. The type could not say
    /// "not read", which is the fault the queued section of the handoff is
    /// about, and it had eight copies.
    pub per_core_usage: Vec<Option<f32>>,
}

/// Condensed memory state for agent context
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryState {
    /// Total RAM (MiB)
    pub total_mb: u64,
    /// Used RAM (MiB)
    pub used_mb: u64,
    /// Available RAM (MiB) -- total minus used, which is each platform's own
    /// "available" figure. See [`MemoryState::from_ram`].
    pub available_mb: u64,
    /// Memory utilization (0-100%)
    pub utilization: f32,
}

impl MemoryState {
    /// Build the agent's memory state from the platform reading.
    ///
    /// **This divided by 1024 twice**, on both Windows and Linux:
    /// `stats.ram.total / 1024 / 1024`. `RamInfo` is in KB -- its fields say so,
    /// and the Windows reader stores `ullTotalPhys / 1024` -- so one division
    /// gives MiB and the second gives GiB, stored in a field named `_mb` and
    /// rendered to the model as "MB". A machine with 100,547,727,360 bytes of
    /// RAM was described to the model as having 93 MB. HANDOFF records the same
    /// factor on two other renderers; this was the one the model reads.
    ///
    /// `available_mb` was filled from `ram.free`. `RamInfo` carries no
    /// "available" figure, and on Linux free excludes reclaimable cache, so it
    /// understated what was available. `total - used` recovers each platform's
    /// own figure: Linux computes `used` as `MemTotal - MemAvailable`, and
    /// Windows as `ullTotalPhys - ullAvailPhys`.
    pub fn from_ram(ram: &crate::core::memory::RamInfo) -> Self {
        const KIB_PER_MIB: u64 = 1024;
        let utilization = if ram.total > 0 {
            (ram.used as f64 / ram.total as f64 * 100.0) as f32
        } else {
            // A reading with no total is not reachable: the Linux reader now
            // fails rather than report zero, and Windows reads it from a
            // syscall that fails the call. Kept as a guard against division.
            0.0
        };
        Self {
            total_mb: ram.total / KIB_PER_MIB,
            used_mb: ram.used / KIB_PER_MIB,
            available_mb: ram.total.saturating_sub(ram.used) / KIB_PER_MIB,
            utilization,
        }
    }
}

/// Condensed system state for agent context
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SystemState {
    /// CPU information
    pub cpu: Option<CpuState>,

    /// Memory information
    pub memory: Option<MemoryState>,

    /// GPU information (only for queried GPUs)
    pub gpus: Vec<GpuState>,

    /// Queried GPUs that were enumerated but whose query failed.
    ///
    /// One failing adapter used to fail the whole state, so the model could
    /// answer nothing -- not about memory, not about the adapter that read
    /// fine. Now the others are reported and this one is named, with the
    /// error, so the model can say which device it cannot see and why.
    #[serde(default, alias = "gpu_errors")]
    pub unreadable_gpus: Vec<UnreadableGpu>,

    /// GPU indices the query asked for that this system does not have.
    ///
    /// These were dropped silently, so the model answered as if the request had
    /// been read. They are named here, with the count the system does have.
    #[serde(default)]
    pub absent_gpus: Vec<AbsentGpu>,

    /// Timestamp of state capture
    pub timestamp: u64,
}

/// A GPU that was enumerated but could not be read.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UnreadableGpu {
    /// The adapter's own index, the same one a readable adapter would have.
    pub index: usize,

    /// The error its query returned.
    pub reason: String,
}

/// A GPU index that was requested but is not present on this system.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AbsentGpu {
    /// The index the query asked for.
    pub index: usize,

    /// How many GPUs this system has, so the reply can say what does exist.
    pub gpu_count: usize,
}

/// Condensed GPU state
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GpuState {
    /// GPU index
    pub index: usize,

    /// GPU name
    pub name: String,

    /// GPU vendor
    pub vendor: String,

    /// Graphics utilization (0-100%)
    /// Utilization percentage, or `None` where the device reports no counter.
    pub utilization: Option<u32>,

    /// Memory used (MB)
    pub memory_used_mb: Option<u64>,

    /// Memory total (MB)
    pub memory_total_mb: Option<u64>,

    /// GPU temperature (Celsius), or `None` when the device exposes no sensor.
    ///
    /// This was a bare `u32` with `None` mapped to `0`, so a card without a readable
    /// sensor was described to the model as being at 0 °C. The model then reported
    /// that to the user as fact and reasoned from it — asked about thermals, it would
    /// draw conclusions from a temperature that was never measured.
    pub temperature_c: Option<u32>,

    /// Power draw (Watts), or `None` when the device reports no power sensor.
    ///
    /// Same reason as [`GpuState::temperature_c`]: this was a bare `f32` with a
    /// missing reading mapped to `0.0`, so an integrated GPU — which reports no
    /// power at all through DXGI or sysfs — was described to the model as drawing
    /// zero watts, and counted as zero in the fleet total.
    pub power_w: Option<f32>,

    /// Power limit (Watts)
    pub power_limit_w: Option<f32>,

    /// GPU clock (MHz)
    pub clock_mhz: Option<u32>,

    /// Memory clock (MHz)
    pub memory_clock_mhz: Option<u32>,

    /// Fan speed (%)
    pub fan_speed_percent: Option<u32>,

    /// Number of processes using this GPU, or `None` where the device's process
    /// query failed.
    ///
    /// This was `dynamic_info.processes.len()`, but no adapter's dynamic sample fills
    /// that list (AMD, Intel and Apple leave it empty), so every such GPU was
    /// reported with zero processes. The count now comes from `Gpu::processes()`.
    pub process_count: Option<usize>,
}

impl SystemState {
    /// Extract system state from monitor based on query
    pub fn from_monitor(monitor: &UnifiedMonitor, query: &Query) -> Result<Self> {
        // Asked of each device, index-aligned with the snapshots. A failed query is `None`.
        let process_counts: Vec<Option<usize>> = monitor
            .gpus()
            .gpus()
            .iter()
            .map(|gpu| gpu.processes().ok().map(|procs| procs.len()))
            .collect();
        let snapshots = monitor.gpus().snapshot_all_partial();
        let absent_gpus = Self::absent_gpus(query, snapshots.len());
        let (gpu_states, unreadable_gpus) =
            Self::select_gpu_states(snapshots, &process_counts, query);

        // Get CPU state (platform-specific)
        let cpu = Self::get_cpu_state();

        // Get memory state (platform-specific)
        let memory = Self::get_memory_state();

        Ok(Self {
            cpu,
            memory,
            gpus: gpu_states,
            unreadable_gpus,
            absent_gpus,
            timestamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs(),
        })
    }

    fn select_gpu_states(
        snapshots: Vec<std::result::Result<GpuInfo, crate::Error>>,
        process_counts: &[Option<usize>],
        query: &Query,
    ) -> (Vec<GpuState>, Vec<UnreadableGpu>) {
        let indices: Vec<usize> = if query.all_gpus || query.gpu_indices.is_empty() {
            (0..snapshots.len()).collect()
        } else {
            query.gpu_indices.clone()
        };
        let mut gpus = Vec::new();
        let mut errors = Vec::new();
        for index in indices {
            match snapshots.get(index) {
                Some(Ok(info)) => {
                    let processes = process_counts.get(index).copied().flatten();
                    gpus.push(Self::gpu_to_state(index, info.clone(), processes));
                }
                Some(Err(error)) => errors.push(UnreadableGpu {
                    index,
                    reason: error.to_string(),
                }),
                None => {}
            }
        }
        (gpus, errors)
    }

    /// Requested GPU indices at or beyond the adapters the system enumerated.
    ///
    /// `select_gpu_states` drops these without a trace, so a question about GPU 3 on
    /// a two-GPU system was answered as if it had been read. Only an explicit list
    /// can name a missing index; an all-GPUs or unqualified query asks for whatever
    /// exists and has nothing to be absent.
    fn absent_gpus(query: &Query, gpu_count: usize) -> Vec<AbsentGpu> {
        if query.all_gpus || query.gpu_indices.is_empty() {
            return Vec::new();
        }
        query
            .gpu_indices
            .iter()
            .filter(|&&index| index >= gpu_count)
            .map(|&index| AbsentGpu { index, gpu_count })
            .collect()
    }

    /// Mean clock across the cores that reported one, or `None` when none did.
    ///
    /// This used to be the first core's clock, published as the CPU's. Each core
    /// clocks independently, so core 0 is one sample of the package, not its
    /// frequency. The mean is over measured per-core values, and the context
    /// string says so.
    fn mean_core_frequency_mhz(cores: &[crate::core::cpu::CpuCore]) -> Option<u64> {
        let known: Vec<u64> = cores
            .iter()
            .filter_map(|c| c.frequency.as_ref().and_then(|f| f.current))
            .map(u64::from)
            .collect();
        if known.is_empty() {
            return None;
        }
        Some(known.iter().sum::<u64>() / known.len() as u64)
    }

    /// Get CPU state from platform-specific APIs
    fn get_cpu_state() -> Option<CpuState> {
        #[cfg(target_os = "windows")]
        {
            if let Ok(stats) = crate::platform::windows::read_cpu_stats() {
                let utilization = 100.0 - stats.total.idle;
                let num_cpus = stats.cores.len();
                return Some(CpuState {
                    // `None` when the model was not read. The model receives
                    // this as text, so it is rendered as unknown, not as a name.
                    name: stats.cores.first().and_then(|c| c.model.clone()),
                    cores: crate::cpu_microarch::physical_cores(),
                    threads: num_cpus,
                    utilization: Some(utilization),
                    temperature_c: None, // Requires admin
                    frequency_mhz: Self::mean_core_frequency_mhz(&stats.cores),
                    per_core_usage: stats
                        .cores
                        .iter()
                        .map(|c| c.idle.map(|i| 100.0 - i))
                        .collect(),
                });
            }
        }

        #[cfg(target_os = "linux")]
        {
            if let Ok(stats) = crate::platform::linux::read_cpu_stats() {
                let utilization = 100.0 - stats.total.idle;
                let num_cpus = stats.cores.len();
                return Some(CpuState {
                    // `None` when the model was not read. The model receives
                    // this as text, so it is rendered as unknown, not as a name.
                    name: stats.cores.first().and_then(|c| c.model.clone()),
                    cores: crate::cpu_microarch::physical_cores(),
                    threads: num_cpus,
                    utilization: Some(utilization),
                    temperature_c: None,
                    frequency_mhz: Self::mean_core_frequency_mhz(&stats.cores),
                    per_core_usage: stats
                        .cores
                        .iter()
                        .map(|c| c.idle.map(|i| 100.0 - i))
                        .collect(),
                });
            }
        }

        #[cfg(target_os = "macos")]
        {
            // macOS. The name, core count and utilisation were all invented
            // here: "Apple Silicon / Intel" -- a guess spanning two
            // architectures -- the logical count as the core count, and 0.0%
            // utilisation beside a comment saying it was not read. The name and
            // physical count now come from `cpu_identity`; utilisation is not
            // read on this path and is absent.
            let identity = crate::cpu_microarch::cpu_identity();
            return Some(CpuState {
                name: identity.model_name.clone(),
                cores: identity.physical_cores,
                threads: std::thread::available_parallelism().map_or(1, usize::from),
                utilization: None,
                temperature_c: None,
                frequency_mhz: None,
                per_core_usage: vec![],
            });
        }

        #[allow(unreachable_code)]
        None
    }

    /// Get memory state from platform-specific APIs
    fn get_memory_state() -> Option<MemoryState> {
        #[cfg(target_os = "windows")]
        {
            if let Ok(stats) = crate::platform::windows::read_memory_stats() {
                return Some(MemoryState::from_ram(&stats.ram));
            }
        }

        #[cfg(target_os = "linux")]
        {
            if let Ok(stats) = crate::platform::linux::read_memory_stats() {
                return Some(MemoryState::from_ram(&stats.ram));
            }
        }

        #[cfg(target_os = "macos")]
        {
            // macOS would need vm_statistics for real values
            return None;
        }

        #[allow(unreachable_code)]
        None
    }

    /// Convert GpuInfo to condensed GpuState
    fn gpu_to_state(index: usize, info: GpuInfo, process_count: Option<usize>) -> GpuState {
        GpuState {
            index,
            name: info.static_info.name,
            vendor: format!("{:?}", info.static_info.vendor),
            utilization: info.dynamic_info.utilization.map(u32::from),
            memory_used_mb: info.dynamic_info.memory.used.map(|v| v / 1024 / 1024),
            memory_total_mb: info.dynamic_info.memory.total.map(|v| v / 1024 / 1024),
            // The reader keeps this signed. `as u32` turned a negative reading into
            // a value near 4.3 billion degrees, so a negative one is withheld instead.
            temperature_c: info
                .dynamic_info
                .thermal
                .temperature
                .and_then(|t| u32::try_from(t).ok()),
            power_w: info.dynamic_info.power.draw.map(|d| d as f32 / 1000.0),
            power_limit_w: info.dynamic_info.power.limit.map(|l| l as f32 / 1000.0),
            clock_mhz: info.dynamic_info.clocks.graphics,
            memory_clock_mhz: info.dynamic_info.clocks.memory,
            fan_speed_percent: info.dynamic_info.thermal.fan_speed.map(|f| f as u32),
            process_count,
        }
    }

    /// Format state as natural language text for agent context
    pub fn to_context_string(&self) -> String {
        let mut context = String::new();
        context.push_str("Current System State:\n");

        // CPU information
        if let Some(cpu) = &self.cpu {
            // Physical and logical named separately; the physical count left
            // out rather than guessed. It said "({} cores)" with the logical
            // count, so a 12-core CPU was described to the model as 24-core.
            let counts = match cpu.cores {
                Some(cores) => format!("{cores} cores, {} threads", cpu.threads),
                None => format!("{} threads", cpu.threads),
            };
            let name = cpu.name.as_deref().unwrap_or("model not read");
            context.push_str(&format!("\nCPU: {} ({})\n", name, counts));
            match cpu.utilization {
                Some(u) => context.push_str(&format!("  Utilization: {:.1}%\n", u)),
                None => context.push_str("  Utilization: not read on this platform\n"),
            }
            if let Some(freq) = cpu.frequency_mhz {
                context.push_str(&format!("  Frequency: {} MHz (mean across cores)\n", freq));
            }
            if let Some(temp) = cpu.temperature_c {
                context.push_str(&format!("  Temperature: {:.1}°C\n", temp));
            }
            if !cpu.per_core_usage.is_empty() && cpu.per_core_usage.len() <= 16 {
                // Show per-core for reasonable core counts
                // A core that reported no idle time is left out of the
                // sentence rather than described as 0% busy. The index is kept
                // so the remaining cores are still named correctly.
                let core_str: Vec<String> = cpu
                    .per_core_usage
                    .iter()
                    .enumerate()
                    .filter_map(|(i, u)| u.map(|u| format!("Core{i}: {u:.0}%")))
                    .collect();
                context.push_str(&format!("  Per-Core: {}\n", core_str.join(", ")));
            }
        }

        // Memory information
        if let Some(mem) = &self.memory {
            context.push_str(&format!(
                "\nMemory: {} / {} MB ({:.1}% used)\n",
                mem.used_mb, mem.total_mb, mem.utilization
            ));
            context.push_str(&format!("  Available: {} MB\n", mem.available_mb));
        }

        // GPU information
        for gpu in &self.gpus {
            context.push_str(&format!(
                "\nGPU {}: {} ({})\n",
                gpu.index, gpu.name, gpu.vendor
            ));
            match gpu.utilization {
                Some(u) => context.push_str(&format!("  Utilization: {u}%\n")),
                None => context.push_str("  Utilization: unavailable\n"),
            }
            match (
                gpu.memory_used_mb,
                gpu.memory_total_mb,
                gpu.memory_usage_percent(),
            ) {
                (Some(used), Some(total), Some(pct)) => {
                    context.push_str(&format!("  Memory: {used} / {total} MB ({pct:.1}%)\n"))
                }
                (Some(used), None, _) => {
                    context.push_str(&format!("  Memory: {used} MB used, capacity unavailable\n"))
                }
                // As with the temperature below: say so, rather than omitting
                // the line and letting a model assume a figure it was not given.
                _ => context.push_str("  Memory: unavailable\n"),
            }
            // Say "unavailable" rather than omitting the line entirely: a model shown
            // no temperature may assume one it was not given, whereas an explicit
            // "unavailable" tells it not to reason about this device's thermals.
            match gpu.temperature_c {
                Some(temp) => context.push_str(&format!("  Temperature: {temp}°C\n")),
                None => context.push_str("  Temperature: unavailable (no sensor)\n"),
            }
            // As with temperature, say so explicitly rather than dropping the line.
            match gpu.power_w {
                Some(power) => {
                    context.push_str(&format!("  Power: {:.1}W", power));
                    if let Some(limit) = gpu.power_limit_w {
                        context.push_str(&format!(" / {:.1}W", limit));
                    }
                    context.push('\n');
                }
                None => context.push_str("  Power: unavailable (no sensor)\n"),
            }

            if let Some(clock) = gpu.clock_mhz {
                context.push_str(&format!("  GPU Clock: {} MHz\n", clock));
            }
            if let Some(mem_clock) = gpu.memory_clock_mhz {
                context.push_str(&format!("  Memory Clock: {} MHz\n", mem_clock));
            }
            if let Some(count) = gpu.process_count.filter(|&n| n > 0) {
                context.push_str(&format!("  Active Processes: {count}\n"));
            }
        }

        for gpu in &self.unreadable_gpus {
            context.push_str(&format!(
                concat!(
                    "\nGPU {}: present, but could not be read ({}). Nothing is known ",
                    "about its state; do not infer it from the other GPUs.\n"
                ),
                gpu.index, gpu.reason
            ));
        }

        for gpu in &self.absent_gpus {
            context.push_str(&format!(
                "\nGPU {}: not present on this system, which has {} GPU{}. Nothing is known about it.\n",
                gpu.index,
                gpu.gpu_count,
                if gpu.gpu_count == 1 { "" } else { "s" }
            ));
        }

        // Give the model the same thresholds IronMonitor uses for its own warnings. Without
        // them it substitutes a guess, and the guess runs cold: a 3090 Ti at 52 °C —
        // an ordinary idle-to-light-load reading — was reported to the user as
        // overheating. These are the constants behind `GpuState::is_hot` and
        // `is_critical`, so the answer and the UI cannot disagree.
        if !self.gpus.is_empty() {
            context.push_str(&format!(
                "\nReference thresholds (used by ironmon's own warnings):\n\
                 - GPU temperature below {hot}°C is normal, including under sustained load.\n\
                 - {hot}°C or above is hot; {crit}°C or above is critical.\n\
                 Do not describe a temperature as high unless it meets these.\n",
                hot = GPU_TEMP_HOT_C,
                crit = GPU_TEMP_CRITICAL_C,
            ));
        }

        context
    }

    /// Get GPU state by index
    pub fn get_gpu(&self, index: usize) -> Option<&GpuState> {
        self.gpus.iter().find(|g| g.index == index)
    }

    /// Get all GPU states
    pub fn all_gpus(&self) -> &[GpuState] {
        &self.gpus
    }

    /// Total power draw across every GPU that reports it.
    ///
    /// `None` when no GPU exposes a power sensor — a sum of nothing is not 0 W, and
    /// reporting it as such told the model the machine was drawing no power. Devices
    /// without a sensor are excluded from the sum, so the result is a lower bound
    /// when the system mixes reporting and non-reporting GPUs.
    pub fn total_power_w(&self) -> Option<f32> {
        let known: Vec<f32> = self.gpus.iter().filter_map(|g| g.power_w).collect();
        (!known.is_empty()).then(|| known.iter().sum())
    }

    /// Average utilization across the GPUs that report one, or `None` when
    /// none does.
    ///
    /// Averaged over the reporting devices rather than over all of them: a
    /// device with no counter used to contribute a zero and drag the mean
    /// down, which reads as spare capacity that may not exist.
    pub fn avg_utilization(&self) -> Option<f32> {
        let reported: Vec<u32> = self.gpus.iter().filter_map(|g| g.utilization).collect();
        if reported.is_empty() {
            return None;
        }
        Some(reported.iter().sum::<u32>() as f32 / reported.len() as f32)
    }

    /// Average temperature across GPUs that report one.
    ///
    /// Returns `None` when no device has a readable sensor. Devices without one are
    /// excluded rather than counted as zero — previously a machine reading 50°C,
    /// 36°C and "unknown" averaged to 28.7°C, which is colder than any card present.
    pub fn avg_temperature(&self) -> Option<f32> {
        let known: Vec<u32> = self.gpus.iter().filter_map(|g| g.temperature_c).collect();
        if known.is_empty() {
            return None;
        }
        Some(known.iter().sum::<u32>() as f32 / known.len() as f32)
    }

    /// Hottest GPU among those reporting a temperature.
    ///
    /// Devices without a sensor are excluded, so an unreadable card is never named
    /// the hottest merely because its unknown reading sorted as zero.
    pub fn hottest_gpu(&self) -> Option<&GpuState> {
        self.gpus
            .iter()
            .filter(|g| g.temperature_c.is_some())
            .max_by_key(|g| g.temperature_c)
    }

    /// Get most utilized GPU
    pub fn most_utilized_gpu(&self) -> Option<&GpuState> {
        self.gpus.iter().max_by_key(|g| g.utilization)
    }
}

impl GpuState {
    /// Memory usage percentage, or `None` where the device reported no
    /// memory figures.
    ///
    /// This returned `0.0` for that case, and [`Self::health_status`] tests the
    /// result against 95% -- so a device whose memory could not be read could
    /// never raise the "memory nearly full" warning. An unread GPU reported as
    /// comfortably empty is a missed alarm, not a safe default.
    pub fn memory_usage_percent(&self) -> Option<f32> {
        let (used, total) = (self.memory_used_mb?, self.memory_total_mb?);
        (total > 0).then_some((used as f32 / total as f32) * 100.0)
    }

    /// Power draw as a percentage of the limit, when both were measured.
    pub fn power_usage_percent(&self) -> Option<f32> {
        match (self.power_w, self.power_limit_w) {
            (Some(power), Some(limit)) if limit > 0.0 => Some((power / limit) * 100.0),
            _ => None,
        }
    }

    /// Whether the GPU is running hot (at or above [`GPU_TEMP_HOT_C`]).
    ///
    /// A device with no readable sensor is not reported as hot: claiming a thermal
    /// condition that was never measured is the failure this type now avoids. Note
    /// the converse also holds — `false` means "not known to be hot", not "known to
    /// be cool". Use [`GpuState::temperature_c`] directly when that distinction
    /// matters.
    pub fn is_hot(&self) -> bool {
        self.temperature_c.is_some_and(|t| t >= GPU_TEMP_HOT_C)
    }

    /// Whether the GPU is critically hot (at or above [`GPU_TEMP_CRITICAL_C`]).
    ///
    /// Same caveat as [`GpuState::is_hot`]: an unreadable sensor is not critical.
    pub fn is_critical(&self) -> bool {
        self.temperature_c.is_some_and(|t| t >= GPU_TEMP_CRITICAL_C)
    }

    /// Whether the GPU is heavily utilized (at or above 80%).
    ///
    /// `false` for a device with no counter, which is the same answer it gave
    /// before -- but `is_idle` is now also `false` there, where it used to be
    /// `true`. An unreadable GPU was being reported as idle, which is the
    /// answer a scheduler acts on.
    pub fn is_busy(&self) -> bool {
        self.utilization.is_some_and(|u| u >= 80)
    }

    /// Whether the GPU is idle (below 10%). `false` when there is no reading.
    pub fn is_idle(&self) -> bool {
        self.utilization.is_some_and(|u| u < 10)
    }

    /// Get health status summary
    pub fn health_status(&self) -> &str {
        if self.is_critical() {
            "CRITICAL: Temperature too high"
        } else if self.is_hot() {
            "WARNING: Temperature elevated"
        } else if self.memory_usage_percent().is_some_and(|p| p > 95.0) {
            "WARNING: Memory nearly full"
        } else if self.is_busy() {
            "BUSY: High utilization"
        } else if self.is_idle() {
            "IDLE: Low utilization"
        } else {
            "HEALTHY: Normal operation"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gpu_snapshot() -> GpuInfo {
        serde_json::from_value(serde_json::json!({
            "static_info": {
                "index": 99, "vendor": "Nvidia", "name": "Test GPU",
                "integrated": false
            },
            "dynamic_info": {
                "utilization": 40,
                "memory": {}, "clocks": {}, "power": {"draw": 100000},
                "thermal": {"temperature": 50}, "pcie": {},
                "engines": {"vendor_specific": []}, "processes": []
            }
        }))
        .unwrap()
    }

    fn mixed_snapshots() -> Vec<std::result::Result<GpuInfo, crate::Error>> {
        vec![
            Ok(gpu_snapshot()),
            Err(crate::Error::GpuError("device disconnected".to_string())),
            Ok(gpu_snapshot()),
        ]
    }

    #[test]
    fn explicit_gpu_index_that_does_not_exist_is_named_in_the_context() {
        // Two adapters, the second asked for explicitly as GPU 3 and not present.
        let query = Query::parse("What is GPU 3 temperature?");
        let absent = SystemState::absent_gpus(&query, 2);
        assert_eq!(absent.len(), 1);
        assert_eq!(absent[0].index, 3);
        assert_eq!(absent[0].gpu_count, 2);

        // An all-GPUs question asks for what exists, so nothing is absent.
        let all = Query::parse("What is the temperature of all GPUs?");
        assert!(SystemState::absent_gpus(&all, 2).is_empty());

        let state = SystemState {
            cpu: None,
            memory: None,
            gpus: Vec::new(),
            unreadable_gpus: Vec::new(),
            absent_gpus: absent,
            timestamp: 0,
        };
        let context = state.to_context_string();
        assert!(
            context.contains(
                "GPU 3: not present on this system, which has 2 GPUs. Nothing is known about it."
            ),
            "{context}"
        );
    }

    #[test]
    fn failed_gpu_preserves_other_readings_and_collection_indices() {
        let (gpus, unreadable_gpus) =
            SystemState::select_gpu_states(mixed_snapshots(), &[], &Query::parse("all GPUs"));
        assert_eq!(gpus.iter().map(|g| g.index).collect::<Vec<_>>(), [0, 2]);
        assert_eq!(unreadable_gpus.len(), 1);
        assert_eq!(unreadable_gpus[0].index, 1);
        let state = SystemState {
            cpu: None,
            memory: Some(MemoryState {
                total_mb: 32768,
                used_mb: 16384,
                available_mb: 16384,
                utilization: 50.0,
            }),
            gpus,
            unreadable_gpus,
            absent_gpus: Vec::new(),
            timestamp: 0,
        };
        let context = state.to_context_string();
        assert!(context.contains("Memory: 16384 / 32768 MB"), "{context}");
        assert!(context.contains("GPU 2: Test GPU"), "{context}");
        assert!(
            context.contains("GPU 1: present, but could not be read ("),
            "{context}"
        );
        assert!(context.contains("device disconnected"), "{context}");
        assert_eq!(state.total_power_w(), Some(200.0));
        assert_eq!(state.avg_utilization(), Some(40.0));
        assert_eq!(state.avg_temperature(), Some(50.0));
        let mut json = serde_json::to_value(&state).unwrap();
        assert!(json["unreadable_gpus"][0].get("value").is_none());
        // Accept state serialized by the local fix before the upstream merge.
        let old_errors = json
            .as_object_mut()
            .unwrap()
            .remove("unreadable_gpus")
            .unwrap();
        json["gpu_errors"] = old_errors;
        let restored: SystemState = serde_json::from_value(json).unwrap();
        assert_eq!(restored.unreadable_gpus[0].index, 1);
        assert!(restored.unreadable_gpus[0]
            .reason
            .contains("device disconnected"));
    }

    #[test]
    fn specific_gpu_query_keeps_its_failure_and_excludes_other_devices() {
        let (gpus, errors) =
            SystemState::select_gpu_states(mixed_snapshots(), &[], &Query::parse("GPU 1"));
        assert!(gpus.is_empty());
        assert_eq!(errors.len(), 1);
        assert_eq!(errors[0].index, 1);
        let (gpus, errors) =
            SystemState::select_gpu_states(mixed_snapshots(), &[], &Query::parse("GPU 2"));
        assert_eq!(gpus.len(), 1);
        assert_eq!(gpus[0].index, 2);
        assert!(errors.is_empty());
    }

    #[test]
    fn every_gpu_can_fail_without_becoming_an_empty_machine() {
        let (gpus, unreadable_gpus) = SystemState::select_gpu_states(
            vec![Err(crate::Error::GpuError(
                "driver unavailable".to_string(),
            ))],
            &[],
            &Query::parse("all GPUs"),
        );
        let state = SystemState {
            cpu: None,
            memory: None,
            gpus,
            unreadable_gpus,
            absent_gpus: Vec::new(),
            timestamp: 0,
        };
        assert!(state
            .to_context_string()
            .contains("GPU 0: present, but could not be read"));
        assert_eq!(state.total_power_w(), None);
        assert_eq!(state.avg_utilization(), None);
        assert_eq!(state.avg_temperature(), None);
        let (gpus, errors) =
            SystemState::select_gpu_states(Vec::new(), &[], &Query::parse("all GPUs"));
        assert!(gpus.is_empty());
        assert!(errors.is_empty());
    }

    #[test]
    fn test_gpu_state_calculations() {
        let gpu = GpuState {
            index: 0,
            name: "Test GPU".to_string(),
            vendor: "NVIDIA".to_string(),
            utilization: Some(75),
            memory_used_mb: Some(8000),
            memory_total_mb: Some(16000),
            temperature_c: Some(65),
            power_w: Some(150.0),
            power_limit_w: Some(200.0),
            clock_mhz: Some(1500),
            memory_clock_mhz: Some(6000),
            fan_speed_percent: Some(60),
            process_count: Some(3),
        };

        assert_eq!(gpu.memory_usage_percent(), Some(50.0));
        assert_eq!(gpu.power_usage_percent(), Some(75.0));
        assert!(!gpu.is_hot());
        assert!(!gpu.is_idle());
        assert!(!gpu.is_busy());
        assert_eq!(gpu.health_status(), "HEALTHY: Normal operation");
    }

    /// A GPU carrying only the fields these tests care about.
    fn gpu(index: usize, temperature_c: Option<u32>) -> GpuState {
        GpuState {
            index,
            name: format!("GPU {index}"),
            vendor: "Test".to_string(),
            utilization: Some(0),
            memory_used_mb: Some(0),
            memory_total_mb: Some(1024),
            temperature_c,
            power_w: None,
            power_limit_w: None,
            clock_mhz: None,
            memory_clock_mhz: None,
            fan_speed_percent: None,
            process_count: None,
        }
    }

    /// A GPU with no temperature sensor must be excluded from thermal aggregates,
    /// not counted as 0°C.
    ///
    /// This is the exact configuration that produced the bug: two NVIDIA cards with
    /// readable sensors alongside an AMD integrated GPU without one. The agent
    /// described the AMD device to the model as "0°C", the model relayed that to the
    /// user as measured fact, and the average of 50/36/unknown came out at 28.7°C —
    /// colder than any card in the machine.
    #[test]
    fn sensorless_gpu_is_excluded_from_thermal_aggregates() {
        let state = SystemState {
            cpu: None,
            memory: None,
            gpus: vec![gpu(0, Some(50)), gpu(1, Some(36)), gpu(2, None)],
            unreadable_gpus: Vec::new(),
            absent_gpus: Vec::new(),
            timestamp: 0,
        };

        // 50 and 36 average to 43. Including the sensorless card as zero would give
        // 28.7, which is colder than every device present.
        assert_eq!(state.avg_temperature(), Some(43.0));

        // The sensorless card must never be named hottest.
        assert_eq!(state.hottest_gpu().map(|g| g.index), Some(0));

        // A thermal condition must not be asserted for an unmeasured device.
        assert!(!state.gpus[2].is_hot());
        assert!(!state.gpus[2].is_critical());

        // The model-facing context must say so explicitly rather than imply a value.
        let context = state.to_context_string();
        assert!(
            context.contains("unavailable"),
            "context must state the temperature is unavailable, got:\n{context}"
        );
        assert!(
            !context.contains("Temperature: 0°C"),
            "context reports an unmeasured device as 0°C:\n{context}"
        );
    }

    /// A negative sensor value must not wrap to a huge unsigned temperature.
    #[test]
    fn negative_temperature_is_withheld_not_wrapped() {
        let mut json = serde_json::json!({
            "static_info": {
                "index": 0, "vendor": "Nvidia", "name": "Test GPU",
                "integrated": false
            },
            "dynamic_info": {
                "memory": {}, "clocks": {}, "power": {},
                "thermal": {"temperature": -1}, "pcie": {},
                "engines": {"vendor_specific": []}, "processes": []
            }
        });
        let info: GpuInfo = serde_json::from_value(json.clone()).unwrap();
        assert_eq!(SystemState::gpu_to_state(0, info, None).temperature_c, None);
        json["dynamic_info"]["thermal"]["temperature"] = serde_json::json!(61);
        let info: GpuInfo = serde_json::from_value(json).unwrap();
        assert_eq!(
            SystemState::gpu_to_state(0, info, None).temperature_c,
            Some(61)
        );
    }

    /// The CPU clock is the mean of the cores that reported one, not core 0's.
    #[test]
    fn cpu_frequency_is_the_mean_of_reporting_cores() {
        let core = |id: usize, current: Option<u32>| crate::core::cpu::CpuCore {
            id,
            online: None,
            governor: None,
            frequency: current.map(|current| crate::core::cpu::CpuFrequency {
                current: Some(current),
                current_is_derived: false,
                min: None,
                max: None,
            }),
            user: None,
            nice: None,
            system: None,
            idle: None,
            model: None,
        };
        let cores = [core(0, Some(4000)), core(1, Some(2000)), core(2, None)];
        assert_eq!(SystemState::mean_core_frequency_mhz(&cores), Some(3000));
        assert_eq!(
            SystemState::mean_core_frequency_mhz(&[core(0, None)]),
            None,
            "no reporting core means no frequency, not zero"
        );
    }

    /// The context must carry the thresholds ironmon judges by, not just raw numbers.
    ///
    /// Asked "is anything overheating?" with a 3090 Ti at 52 °C in context, a local
    /// model answered that it was, "above the typical operating threshold" — a
    /// threshold it invented because it was given none. The numbers here are the same
    /// constants `is_hot`/`is_critical` use, so the prose and the warnings agree.
    #[test]
    fn context_states_the_thresholds_it_judges_by() {
        let state = SystemState {
            cpu: None,
            memory: None,
            gpus: vec![gpu(0, Some(52))],
            unreadable_gpus: Vec::new(),
            absent_gpus: Vec::new(),
            timestamp: 0,
        };

        let context = state.to_context_string();
        assert!(
            context.contains(&format!("{GPU_TEMP_HOT_C}°C or above is hot")),
            "context omits the hot threshold:\n{context}"
        );
        assert!(
            context.contains(&format!("{GPU_TEMP_CRITICAL_C}°C or above is critical")),
            "context omits the critical threshold:\n{context}"
        );

        // A machine with no GPU should not be handed GPU thresholds.
        let empty = SystemState {
            cpu: None,
            memory: None,
            gpus: Vec::new(),
            unreadable_gpus: Vec::new(),
            absent_gpus: Vec::new(),
            timestamp: 0,
        };
        assert!(!empty.to_context_string().contains("Reference thresholds"));
    }

    /// One adapter whose query fails must not blank the others, and the model
    /// must be told it exists rather than left to believe the machine has one
    /// GPU fewer.
    #[test]
    fn an_unreadable_gpu_is_named_and_does_not_hide_the_others() {
        let state = SystemState {
            cpu: None,
            memory: None,
            gpus: vec![gpu(0, Some(50))],
            unreadable_gpus: vec![UnreadableGpu {
                index: 1,
                reason: "NVML: driver not loaded".to_string(),
            }],
            absent_gpus: Vec::new(),
            timestamp: 0,
        };
        let context = state.to_context_string();
        assert!(context.contains("GPU 0:"), "{context}");
        assert!(
            context.contains("GPU 1: present, but could not be read (NVML: driver not loaded)"),
            "{context}"
        );
    }

    /// **The context the model is actually given** must not call logical
    /// processors cores, and must not report utilisation that was not read.
    ///
    /// This is `agent::state`, which `agent::engine` hands to the model -- not
    /// `backend::FullSystemState`, which has no production caller and was
    /// fixed first under the mistaken belief that it was this one.
    #[test]
    fn the_model_is_told_physical_and_logical_cores_and_no_invented_utilisation() {
        let cpu = |cores, utilization| CpuState {
            name: Some("AMD Ryzen 9 9900X 12-Core Processor".to_string()),
            cores,
            threads: 24,
            utilization,
            temperature_c: None,
            frequency_mhz: None,
            per_core_usage: Vec::new(),
        };
        let state = |c| SystemState {
            cpu: Some(c),
            memory: None,
            gpus: Vec::new(),
            unreadable_gpus: Vec::new(),
            absent_gpus: Vec::new(),
            timestamp: 0,
        };

        let ctx = state(cpu(Some(12), Some(10.0))).to_context_string();
        assert!(ctx.contains("12 cores, 24 threads"), "{ctx}");
        assert!(
            !ctx.contains("24 cores"),
            "logical count labelled as cores: {ctx}"
        );
        assert!(ctx.contains("Utilization: 10.0%"), "{ctx}");

        // What macOS produces: no physical count, no utilisation read.
        let ctx = state(cpu(None, None)).to_context_string();
        assert!(ctx.contains("(24 threads)"), "{ctx}");
        assert!(
            !ctx.contains("cores"),
            "no physical count, so no core count: {ctx}"
        );
        assert!(
            !ctx.contains("Utilization: 0"),
            "an unread utilisation must not reach the model as idle: {ctx}"
        );
        assert!(ctx.contains("not read on this platform"), "{ctx}");
    }

    /// RAM is in KB; the agent context is in MiB. One division, not two.
    ///
    /// The figures are this machine's: 100,547,727,360 bytes is 98,191,140
    /// KiB. Divided twice it is 93 -- which the model was told was megabytes.
    #[test]
    fn memory_reaches_the_model_in_mebibytes_not_gibibytes() {
        let ram = crate::core::memory::RamInfo {
            total: 98_191_140,
            used: 49_095_570,
            free: Some(10_000_000),
            buffers: None,
            cached: None,
            shared: None,
            lfb: None,
        };
        let m = MemoryState::from_ram(&ram);
        assert_eq!(m.total_mb, 95_889, "98,191,140 KiB is 95,889 MiB");
        assert_eq!(m.used_mb, 47_944);
        assert_eq!(
            m.available_mb,
            (98_191_140 - 49_095_570) / 1024,
            "available is total minus used, not `free`"
        );
        assert!((m.utilization - 50.0).abs() < 0.01);
    }

    #[test]
    fn test_system_state_aggregations() {
        let state = SystemState {
            cpu: Some(CpuState {
                name: Some("Test CPU".to_string()),
                cores: Some(8),
                threads: 16,
                utilization: Some(45.0),
                temperature_c: Some(55.0),
                frequency_mhz: Some(3600),
                per_core_usage: vec![40.0, 50.0, 45.0, 42.0, 48.0, 46.0, 44.0, 50.0]
                    .into_iter()
                    .map(Some)
                    .collect(),
            }),
            memory: Some(MemoryState {
                total_mb: 32768,
                used_mb: 16384,
                available_mb: 16384,
                utilization: 50.0,
            }),
            gpus: vec![
                GpuState {
                    index: 0,
                    name: "GPU 0".to_string(),
                    vendor: "NVIDIA".to_string(),
                    utilization: Some(50),
                    memory_used_mb: Some(4000),
                    memory_total_mb: Some(8000),
                    temperature_c: Some(60),
                    power_w: Some(100.0),
                    power_limit_w: Some(150.0),
                    clock_mhz: None,
                    memory_clock_mhz: None,
                    fan_speed_percent: None,
                    process_count: Some(2),
                },
                GpuState {
                    index: 1,
                    name: "GPU 1".to_string(),
                    vendor: "AMD".to_string(),
                    utilization: Some(80),
                    memory_used_mb: Some(6000),
                    memory_total_mb: Some(8000),
                    temperature_c: Some(75),
                    power_w: Some(120.0),
                    power_limit_w: Some(180.0),
                    clock_mhz: None,
                    memory_clock_mhz: None,
                    fan_speed_percent: None,
                    process_count: Some(1),
                },
            ],
            unreadable_gpus: Vec::new(),
            absent_gpus: Vec::new(),
            timestamp: 0,
        };

        assert_eq!(state.total_power_w(), Some(220.0));
        assert_eq!(state.avg_utilization(), Some(65.0));
        assert_eq!(state.avg_temperature(), Some(67.5));
        assert_eq!(state.hottest_gpu().unwrap().index, 1);
        assert_eq!(state.most_utilized_gpu().unwrap().index, 1);

        // Test CPU state
        assert!(state.cpu.is_some());
        assert_eq!(state.cpu.as_ref().unwrap().utilization, Some(45.0));

        // Test memory state
        assert!(state.memory.is_some());
        assert_eq!(state.memory.as_ref().unwrap().utilization, 50.0);
    }
}
