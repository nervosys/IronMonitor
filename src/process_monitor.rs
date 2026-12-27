//! Unified Process Monitoring with GPU Attribution
//!
//! This module provides cross-platform process monitoring with GPU usage attribution.
//! It combines system-wide process enumeration with GPU-specific process tracking from
//! NVIDIA NVML, AMD sysfs, and Intel GPU drivers.
//!
//! The [`ProcessMonitor`] correlates system processes with GPU usage by matching process IDs
//! (PIDs) from GPU driver data with information from `/proc` (Linux), task manager (Windows),
//! or similar platform-specific sources.
//!
//! # Examples
//!
//! ## Basic Process Monitoring
//!
//! ```no_run
//! use ironmonitor::{ProcessMonitor, GpuCollection};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! // Create monitor with GPU attribution
//! let gpus = GpuCollection::auto_detect()?;
//! let mut monitor = ProcessMonitor::with_gpus(gpus)?;
//!
//! // Get all processes
//! let processes = monitor.processes()?;
//! println!("Total processes: {}", processes.len());
//!
//! // Get GPU processes only
//! let gpu_processes = monitor.gpu_processes()?;
//! println!("GPU processes: {}", gpu_processes.len());
//! # Ok(())
//! # }
//! ```
//!
//! ## Top GPU Consumers
//!
//! ```no_run
//! use ironmonitor::{ProcessMonitor, GpuCollection};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let gpus = GpuCollection::auto_detect()?;
//! let mut monitor = ProcessMonitor::with_gpus(gpus)?;
//!
//! // Get top 10 processes by GPU memory usage
//! let top_gpu = monitor.processes_by_gpu_memory()?;
//! println!("Top GPU consumers:");
//! for proc in top_gpu.iter().take(10) {
//!     println!("  {} (PID {}): {} MB on {} GPUs",
//!         proc.name,
//!         proc.pid,
//!         proc.gpu_memory_mb()
//!             .map_or_else(|| "n/a".to_string(), |mb| format!("{mb:.0}")),
//!         proc.gpu_count()
//!             .map_or_else(|| "n/a".to_string(), |n| n.to_string()),
//!     );
//! }
//! # Ok(())
//! # }
//! ```
//!
//! ## Top CPU Consumers
//!
//! ```no_run
//! use ironmonitor::{ProcessMonitor, GpuCollection};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let gpus = GpuCollection::auto_detect()?;
//! let mut monitor = ProcessMonitor::with_gpus(gpus)?;
//!
//! // Get top 10 processes by CPU usage
//! let top_cpu = monitor.processes_by_cpu()?;
//! println!("Top CPU consumers:");
//! for proc in top_cpu.iter().take(10) {
//!     // `None` for a process too new to have a lifetime average yet.
//!     match proc.cpu_percent {
//!         Some(cpu) => println!("  {} (PID {}): {cpu:.1}%", proc.name, proc.pid),
//!         None => println!("  {} (PID {}): not yet known", proc.name, proc.pid),
//!     }
//! }
//! # Ok(())
//! # }
//! ```
//!
//! ## Monitor Specific Process
//!
//! ```no_run
//! use ironmonitor::{ProcessMonitor, GpuCollection};
//!
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! let gpus = GpuCollection::auto_detect()?;
//! let mut monitor = ProcessMonitor::with_gpus(gpus)?;
//!
//! // Get specific process by PID
//! if let Some(proc) = monitor.process_by_pid(1234)? {
//!     println!("Process: {}", proc.name);
//!     if let Some(cpu) = proc.cpu_percent {
//!         println!("CPU: {cpu:.1}%");
//!     }
//!     println!("Memory: {} MB", proc.memory_bytes / 1024 / 1024);
//!     match proc.gpu_memory_mb() {
//!         Some(mb) => println!("GPU Memory: {mb:.0} MB"),
//!         None => println!("GPU Memory: not reported by the driver"),
//!     }
//!     println!("Using GPUs: {:?}", proc.gpu_indices);
//! }
//! # Ok(())
//! # }
//! ```
//!
//! # Platform Support
//!
//! | Platform | Process Enum | GPU Attribution | CPU % | Memory | User |
//! |----------|--------------|-----------------|-------|--------|------|
//! | Linux    | ✅ /proc      | ✅ All vendors  | ✅    | ✅     | ✅   |
//! | Windows  | ✅ Win32 API  | 🚧              | ✅    | ✅     | ✅   |
//! | macOS    | ✅ libproc    | 🚧              | ✅    | ✅     | 🚧   |

use crate::error::{IronError, Result};
use crate::gpu::GpuCollection;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Process category for smart classification
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum ProcessCategory {
    /// System kernel and core OS processes
    System,
    /// System services and daemons
    Service,
    /// Desktop environment and window managers
    Desktop,
    /// Web browsers
    Browser,
    /// Development tools (IDEs, compilers, debuggers)
    Development,
    /// AI/ML frameworks and tools
    AiMl,
    /// Games and game engines
    Gaming,
    /// Media players and editors
    Media,
    /// Communication apps (chat, video calls)
    Communication,
    /// Productivity apps (office, notes)
    Productivity,
    /// Containers and virtualization
    Container,
    /// Network and security tools
    Network,
    /// Database servers
    Database,
    /// Holds a GPU context, and nothing else identifies it.
    ///
    /// Not a claim that the process is computing on the GPU: on Windows every
    /// windowed application holds one, and NVML reports `C+G` for all of them.
    GpuCompute,
    /// Shell and terminal processes
    Shell,
    /// User applications (uncategorized)
    Application,
    /// Unknown/unclassified processes
    #[default]
    Unknown,
}

impl ProcessCategory {
    /// Classify a process by its name and characteristics
    pub fn classify(name: &str, user: Option<&str>, is_gpu_process: bool) -> Self {
        let name_lower = name.to_lowercase();

        // A process holding a GPU context is not thereby a GPU workload.
        //
        // This branch used to run first and end with `return Self::GpuCompute`
        // for anything not matching an AI/ML or game name, so every windowed
        // application on Windows landed there: `ironmon cli processes` reported
        // 24 processes under "GPU Compute", the top five being
        // WindowsTerminal.exe, brave.exe, Code.exe and a Logitech settings
        // agent. `nvidia-smi` labels all of them `C+G` with `[N/A]` memory —
        // they are drawing windows.
        //
        // The AI/ML and game checks stay here, because a GPU context plus one
        // of those names is real evidence. Everything else falls through to be
        // classified by what it is, so a browser is a browser.
        if is_gpu_process {
            // AI/ML specific
            if Self::matches_any(
                &name_lower,
                &[
                    "python",
                    "python3",
                    "jupyter",
                    "conda",
                    "pytorch",
                    "tensorflow",
                    "torch",
                    "ollama",
                    "llama",
                    "whisper",
                    "stable-diffusion",
                    "comfyui",
                    "automatic1111",
                    "onnx",
                    "triton",
                    "vllm",
                    "tgi",
                ],
            ) {
                return Self::AiMl;
            }
            // Games
            if Self::matches_any(
                &name_lower,
                &[
                    "steam", "game", "unity", "unreal", "godot", "wine", "proton", "lutris",
                    "heroic", "bottles",
                ],
            ) {
                return Self::Gaming;
            }
            // No `return Self::GpuCompute` here. Fall through.
        }

        // System processes (PID 1, kernel threads, etc.)
        if Self::matches_any(
            &name_lower,
            &[
                "init",
                "systemd",
                "kernel",
                "kthread",
                "ksoftirq",
                "kworker",
                "rcu_",
                "migration",
                "watchdog",
                "cpuhp",
                "idle",
                "swapper",
                "launchd",
                "system",
                "csrss",
                "smss",
                "wininit",
                "services",
                "lsass",
                "svchost",
                "dwm",
                "ntoskrnl",
            ],
        ) {
            return Self::System;
        }

        // Services and daemons
        if Self::matches_any(
            &name_lower,
            &[
                "cron",
                "crond",
                "atd",
                "cupsd",
                "avahi",
                "dbus",
                "udev",
                "polkit",
                "udisks",
                "accounts-daemon",
                "colord",
                "fwupd",
                "gdm",
                "lightdm",
                "sddm",
                "login",
                "getty",
                "agetty",
                "su",
                "sudo",
                "ssh",
                "sshd",
                "rsyslog",
                "journald",
                "logind",
                "networkmanager",
                "wpa_supplicant",
                "dhclient",
                "thermald",
                "irqbalance",
                "snapd",
                "flatpak",
                "packagekit",
                "apt",
                "dnf",
                "yum",
                "pacman",
                "zypper",
            ],
        ) {
            return Self::Service;
        }

        // Desktop environments
        if Self::matches_any(
            &name_lower,
            &[
                "gnome",
                "kde",
                "plasma",
                "xfce",
                "mate",
                "cinnamon",
                "lxde",
                "lxqt",
                "i3",
                "sway",
                "hyprland",
                "awesome",
                "bspwm",
                "dwm",
                "openbox",
                "fluxbox",
                "xorg",
                "x11",
                "wayland",
                "mutter",
                "kwin",
                "picom",
                "compton",
                "compositor",
                "nautilus",
                "dolphin",
                "thunar",
                "nemo",
                "caja",
                "pcmanfm",
                "explorer",
                "finder",
                "gvfs",
                "tracker",
                "baloo",
                "mimeapps",
                "xdg-",
            ],
        ) {
            return Self::Desktop;
        }

        // Browsers
        if Self::matches_any(
            &name_lower,
            &[
                "firefox",
                "chrome",
                "chromium",
                "brave",
                "edge",
                "safari",
                "opera",
                "vivaldi",
                "librewolf",
                "waterfox",
                "tor-browser",
                "qutebrowser",
                "web-content",
                "webextension",
                "gpu-process",
            ],
        ) {
            return Self::Browser;
        }

        // Development tools
        if Self::matches_any(
            &name_lower,
            &[
                "code",
                "vscode",
                "codium",
                "vim",
                "nvim",
                "neovim",
                "emacs",
                "sublime",
                "atom",
                "jetbrains",
                "idea",
                "pycharm",
                "webstorm",
                "clion",
                "rider",
                "goland",
                "rust-analyzer",
                "gopls",
                "clangd",
                "pylsp",
                "tsserver",
                "node",
                "npm",
                "yarn",
                "pnpm",
                "cargo",
                "rustc",
                "gcc",
                "g++",
                "clang",
                "make",
                "cmake",
                "ninja",
                "git",
                "gh",
                "gdb",
                "lldb",
                "valgrind",
                "strace",
                "ltrace",
                "perf",
                "htop",
                "btop",
                "top",
                "docker-compose",
                "kubectl",
            ],
        ) {
            return Self::Development;
        }

        // AI/ML tools (non-GPU or pre-GPU detection)
        if Self::matches_any(
            &name_lower,
            &[
                "python", "python3", "jupyter", "ipython", "conda", "pip", "poetry", "pdm", "uv",
                "ruff", "mypy",
            ],
        ) {
            return Self::AiMl;
        }

        // Media
        if Self::matches_any(
            &name_lower,
            &[
                "vlc",
                "mpv",
                "mplayer",
                "totem",
                "celluloid",
                "parole",
                "rhythmbox",
                "spotify",
                "audacious",
                "clementine",
                "lollypop",
                "gimp",
                "inkscape",
                "krita",
                "blender",
                "kdenlive",
                "shotcut",
                "obs",
                "ffmpeg",
                "handbrake",
                "audacity",
                "ardour",
                "lmms",
                "darktable",
                "rawtherapee",
                "digikam",
                "shotwell",
                "eog",
                "gwenview",
                "feh",
                "sxiv",
                "mpd",
                "pulseaudio",
                "pipewire",
                "wireplumber",
                "alsa",
                "jack",
            ],
        ) {
            return Self::Media;
        }

        // Communication
        if Self::matches_any(
            &name_lower,
            &[
                "discord",
                "slack",
                "teams",
                "zoom",
                "skype",
                "telegram",
                "signal",
                "element",
                "matrix",
                "thunderbird",
                "evolution",
                "geary",
                "mutt",
                "neomutt",
                "weechat",
                "irssi",
                "hexchat",
            ],
        ) {
            return Self::Communication;
        }

        // Productivity
        if Self::matches_any(
            &name_lower,
            &[
                "libreoffice",
                "soffice",
                "writer",
                "calc",
                "impress",
                "obsidian",
                "notion",
                "joplin",
                "simplenote",
                "standard-notes",
                "zettlr",
                "logseq",
                "roam",
                "okular",
                "evince",
                "zathura",
                "calibre",
                "foliate",
                "gnome-calendar",
                "gnome-contacts",
            ],
        ) {
            return Self::Productivity;
        }

        // Containers & Virtualization
        if Self::matches_any(
            &name_lower,
            &[
                "docker",
                "containerd",
                "runc",
                "cri-o",
                "podman",
                "buildah",
                "skopeo",
                "kubernetes",
                "kubelet",
                "k3s",
                "k8s",
                "minikube",
                "qemu",
                "kvm",
                "libvirt",
                "virt-manager",
                "virtualbox",
                "vmware",
                "vagrant",
                "lxc",
                "lxd",
                "incus",
                "systemd-nspawn",
            ],
        ) {
            return Self::Container;
        }

        // Network & Security
        if Self::matches_any(
            &name_lower,
            &[
                "nginx",
                "apache",
                "httpd",
                "caddy",
                "traefik",
                "haproxy",
                "squid",
                "dnsmasq",
                "bind",
                "named",
                "unbound",
                "pihole",
                "openvpn",
                "wireguard",
                "iptables",
                "nftables",
                "firewalld",
                "ufw",
                "fail2ban",
                "snort",
                "suricata",
                "wireshark",
                "tcpdump",
                "nmap",
                "curl",
                "wget",
                "rsync",
                "syncthing",
                "rclone",
            ],
        ) {
            return Self::Network;
        }

        // Databases
        if Self::matches_any(
            &name_lower,
            &[
                "postgres",
                "postgresql",
                "mysql",
                "mariadb",
                "sqlite",
                "mongodb",
                "redis",
                "memcached",
                "elasticsearch",
                "opensearch",
                "cassandra",
                "couchdb",
                "influxdb",
                "clickhouse",
                "duckdb",
            ],
        ) {
            return Self::Database;
        }

        // Gaming (non-GPU or waiting for GPU)
        if Self::matches_any(
            &name_lower,
            &[
                "steam",
                "steamwebhelper",
                "game",
                "unity",
                "unreal",
                "godot",
                "wine",
                "proton",
                "lutris",
                "heroic",
                "bottles",
                "gamescope",
                "mangohud",
                "gamemode",
            ],
        ) {
            return Self::Gaming;
        }

        // Shells
        if Self::matches_any(
            &name_lower,
            &[
                "bash",
                "zsh",
                "fish",
                "sh",
                "dash",
                "ksh",
                "tcsh",
                "csh",
                "powershell",
                "pwsh",
                "cmd",
                "terminal",
                "konsole",
                "gnome-terminal",
                "alacritty",
                "kitty",
                "wezterm",
                "foot",
                "tilix",
                "terminator",
                "tmux",
                "screen",
                "byobu",
            ],
        ) {
            return Self::Shell;
        }

        // Check user context - root/system users often run services
        if let Some(u) = user {
            let u_lower = u.to_lowercase();
            if u_lower == "root" || u_lower == "system" || u_lower.starts_with("_") {
                return Self::Service;
            }
        }

        // A GPU-holding process that matches nothing by name is still worth
        // separating from the general Unknown pile — but only after every
        // name-based category has had its turn, so a browser is a browser.
        if is_gpu_process {
            return Self::GpuCompute;
        }

        Self::Unknown
    }

    /// Check if the name contains any pattern as a whole word. A bare substring
    /// match read `obsidian` as `obs`, the OBS recorder, and so classified a
    /// notes app as media.
    fn matches_any(name: &str, patterns: &[&str]) -> bool {
        patterns.iter().any(|p| contains_whole_word(name, p))
    }

    /// Get display name for the category
    pub fn display_name(&self) -> &'static str {
        match self {
            Self::System => "System",
            Self::Service => "Services",
            Self::Desktop => "Desktop",
            Self::Browser => "Browsers",
            Self::Development => "Development",
            Self::AiMl => "AI/ML",
            Self::Gaming => "Gaming",
            Self::Media => "Media",
            Self::Communication => "Communication",
            Self::Productivity => "Productivity",
            Self::Container => "Containers",
            Self::Network => "Network",
            Self::Database => "Database",
            Self::GpuCompute => "Using GPU",
            Self::Shell => "Shell",
            Self::Application => "Applications",
            Self::Unknown => "Other",
        }
    }

    /// Get an emoji/icon for the category
    pub fn icon(&self) -> &'static str {
        match self {
            Self::System => "⚙️",
            Self::Service => "🔧",
            Self::Desktop => "🖥️",
            Self::Browser => "🌐",
            Self::Development => "💻",
            Self::AiMl => "🤖",
            Self::Gaming => "🎮",
            Self::Media => "🎵",
            Self::Communication => "💬",
            Self::Productivity => "📝",
            Self::Container => "📦",
            Self::Network => "🌍",
            Self::Database => "🗄️",
            Self::GpuCompute => "🔥",
            Self::Shell => "🐚",
            Self::Application => "📱",
            Self::Unknown => "❓",
        }
    }

    /// Get all categories in display order
    pub fn all() -> &'static [ProcessCategory] {
        &[
            Self::AiMl,
            Self::GpuCompute,
            Self::Gaming,
            Self::Browser,
            Self::Development,
            Self::Media,
            Self::Communication,
            Self::Productivity,
            Self::Container,
            Self::Database,
            Self::Network,
            Self::Desktop,
            Self::Service,
            Self::System,
            Self::Shell,
            Self::Application,
            Self::Unknown,
        ]
    }
}

impl std::fmt::Display for ProcessCategory {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.display_name())
    }
}

/// GPU process type classification for process monitoring
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ProcessGpuType {
    /// Process uses graphics rendering (3D, OpenGL, Vulkan, DirectX)
    Graphical,
    /// Process uses compute workloads (CUDA, OpenCL, SYCL)
    Compute,
    /// Process uses both graphics and compute
    GraphicalCompute,
    /// Unknown or unable to determine
    Unknown,
}

impl ProcessGpuType {
    /// Create from engine usage pattern
    pub fn from_engine_usage(gfx: u64, compute: u64) -> Self {
        match (gfx > 0, compute > 0) {
            (true, true) => Self::GraphicalCompute,
            (true, false) => Self::Graphical,
            (false, true) => Self::Compute,
            (false, false) => Self::Unknown,
        }
    }
}

impl std::fmt::Display for ProcessGpuType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Graphical => write!(f, "Graphics"),
            Self::Compute => write!(f, "Compute"),
            Self::GraphicalCompute => write!(f, "Gfx+Compute"),
            Self::Unknown => write!(f, "Unknown"),
        }
    }
}

/// Unified process information with GPU attribution
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcessMonitorInfo {
    /// Process ID
    pub pid: u32,
    /// Parent Process ID
    pub parent_pid: Option<u32>,
    /// Process name/command
    pub name: String,
    /// User running the process
    pub user: Option<String>,
    /// Process category (smart classification)
    pub category: ProcessCategory,
    /// CPU usage percentage: the delta between two samples of this process.
    /// `None` until a previous sample exists (see
    /// [`ProcessMonitor::sample_cpu_times`]), since a lifetime average is not
    /// current usage. This used to report the lifetime average on the first
    /// sample, and before that it divided by an assumed one second or reported 0%.
    pub cpu_percent: Option<f32>,
    /// Memory usage in bytes (Working Set / RSS)
    pub memory_bytes: u64,
    /// Virtual memory in bytes, in each platform's own measure. Linux: the
    /// address-space size (`vsize`). Windows: the committed private bytes
    /// (`PagefileUsage`), not the address-space size. macOS: the virtual size
    /// from `proc_taskinfo`. The three are not directly comparable.
    pub virtual_memory_bytes: u64,
    /// Private memory in bytes (unique to this process)
    ///
    /// `None` where it is not read: Linux would need `smaps_rollup` and macOS
    /// has no per-process private figure in `proc_taskinfo`. Both used to
    /// report 0, a process with no private memory at all.
    pub private_bytes: Option<u64>,
    /// Number of threads
    pub thread_count: u32,
    /// Number of open handles (Windows) or file descriptors (Unix), or `None`
    /// where it could not be read.
    ///
    /// These three were `u64`/`u32` set to `0` whenever the source was
    /// unavailable: on Linux `/proc/<pid>/io` and `/proc/<pid>/fd` are
    /// unreadable for other users' processes without privilege -- 51 of 72
    /// processes under WSL2 when this was written -- and macOS set all three
    /// to `0` beside comments saying they were not read. The TUI drew those
    /// processes as having done no I/O.
    pub handle_count: Option<u32>,
    /// I/O read bytes since process start, or `None` where not read.
    pub io_read_bytes: Option<u64>,
    /// I/O write bytes since process start, or `None` where not read.
    pub io_write_bytes: Option<u64>,
    /// Process start time (Unix timestamp in seconds)
    pub start_time: Option<u64>,
    /// GPU indices this process is using. `None` when GPU attribution did not
    /// run: the monitor has no GPU collection, because `GpuCollection::auto_detect`
    /// failed or the monitor was built without GPUs. `Some(vec![])` means
    /// attribution ran and found no GPU use. This was a `Vec`, empty in both
    /// cases, so a failed GPU query read as a machine with no GPU.
    pub gpu_indices: Option<Vec<usize>>,
    /// GPU memory usage per GPU (GPU index -> memory in bytes).
    ///
    /// A device that reports no figure for this process has no entry, rather
    /// than an entry of zero.
    pub gpu_memory_per_device: HashMap<usize, u64>,
    /// Total GPU memory across every device that reported one, or `None` when
    /// no device did.
    ///
    /// This was `u64`, and the attribution loop wrote
    /// `gpu_proc.memory_usage.unwrap_or(0)` into it. NVML does not expose
    /// per-process GPU memory under Windows' WDDM driver model — `nvidia-smi`
    /// prints `[N/A]` for every process on this desktop — so every
    /// GPU-attributed process reported 0.0 MB as though measured.
    /// `observability/api.rs` already had to guard `> 0` to undo it.
    pub total_gpu_memory_bytes: Option<u64>,
    /// Process state (R=Running, S=Sleeping, D=Disk sleep, Z=Zombie, T=Stopped,
    /// U=Unknown). On macOS, `I` is an idle task, or one still being created.
    ///
    /// `U` is not a Linux state code: it means this platform did not tell us. Windows
    /// has no per-process state — scheduling state lives on threads — and the
    /// enumeration here used to report `'R'` for every process, which made the UI
    /// claim all 420 processes on an idle desktop were running and none were asleep.
    pub state: char,
    /// Process priority, in the platform's own units. The units differ and are
    /// not comparable across platforms:
    ///
    /// - Linux: the kernel's `priority` field from `/proc/<pid>/stat`. For an
    ///   ordinary task this is `nice + 20` (0 to 39); a real-time task is
    ///   negative (-2 to -100).
    /// - Windows: the process priority class constant from `GetPriorityClass`
    ///   (`0x40` idle, `0x4000` below normal, `0x20` normal, `0x8000` above
    ///   normal, `0x80` high, `0x100` realtime). `None` when the call fails. It
    ///   used to be `Some(0)`, which is not a class.
    /// - macOS: the task's scheduling priority from `proc_taskinfo`
    ///   (`pti_priority`, a Mach priority on a 0 to 127 scale, where 31 is the
    ///   usual default). It is not a nice value.
    pub priority: Option<i32>,

    // nvtop feature parity: Per-process engine utilization
    /// GPU graphics engine time used (nanoseconds)
    pub gfx_engine_used: Option<u64>,
    /// GPU compute engine time used (nanoseconds)
    pub compute_engine_used: Option<u64>,
    /// GPU encoder time used (nanoseconds)
    pub enc_engine_used: Option<u64>,
    /// GPU decoder time used (nanoseconds)
    pub dec_engine_used: Option<u64>,
    /// GPU usage percentage (0-100)
    pub gpu_usage_percent: Option<f32>,
    /// Encoder usage percentage (0-100)
    pub encoder_usage_percent: Option<f32>,
    /// Decoder usage percentage (0-100)
    pub decoder_usage_percent: Option<f32>,
    /// GPU process type (Graphics, Compute, Mixed)
    pub gpu_process_type: ProcessGpuType,
    /// GPU memory percentage of total device memory
    pub gpu_memory_percentage: Option<f32>,
    /// Cumulative CPU time in microseconds (used for delta-based CPU% calculation)
    #[serde(skip)]
    pub cpu_time_us: u64,
}

impl ProcessMonitorInfo {
    /// Get total CPU usage percentage
    pub fn cpu_usage(&self) -> Option<f32> {
        self.cpu_percent
    }

    /// Get memory usage in megabytes
    pub fn memory_mb(&self) -> f64 {
        self.memory_bytes as f64 / (1024.0 * 1024.0)
    }

    /// Total GPU memory in megabytes, or `None` where no device reported it.
    pub fn gpu_memory_mb(&self) -> Option<f64> {
        self.total_gpu_memory_bytes
            .map(|b| b as f64 / (1024.0 * 1024.0))
    }

    /// Whether the process is using any GPU. `None` when GPU attribution did not
    /// run, so the answer is unknown rather than no.
    pub fn is_gpu_process(&self) -> Option<bool> {
        self.gpu_indices.as_ref().map(|gpus| !gpus.is_empty())
    }

    /// Number of GPUs used by this process, or `None` when attribution did not
    /// run.
    pub fn gpu_count(&self) -> Option<usize> {
        self.gpu_indices.as_ref().map(Vec::len)
    }

    /// Get the process category
    pub fn category(&self) -> ProcessCategory {
        self.category
    }

    /// Reclassify the process (e.g., after GPU attribution is added)
    pub fn reclassify(&mut self) {
        self.category = ProcessCategory::classify(
            &self.name,
            self.user.as_deref(),
            self.is_gpu_process() == Some(true),
        );
    }
}

/// Statistics for a process category
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CategoryStats {
    /// The category
    pub category: ProcessCategory,
    /// Number of processes in this category
    pub process_count: usize,
    /// Number of GPU-using processes in this category
    pub gpu_process_count: usize,
    /// Total CPU usage percentage across all processes
    /// Sum of the members' CPU, or `None` when any member's is not yet known.
    pub total_cpu_percent: Option<f32>,
    /// Total memory usage in bytes
    pub total_memory_bytes: u64,
    /// Total GPU memory over the processes in this category that reported
    /// one, or `None` when none of them did. See
    /// [`ProcessMonitorInfo::total_gpu_memory_bytes`].
    pub total_gpu_memory_bytes: Option<u64>,
}

impl CategoryStats {
    /// Get memory usage in MB
    pub fn memory_mb(&self) -> f64 {
        self.total_memory_bytes as f64 / (1024.0 * 1024.0)
    }

    /// GPU memory in MB over the processes that reported one, or `None`.
    pub fn gpu_memory_mb(&self) -> Option<f64> {
        self.total_gpu_memory_bytes
            .map(|b| b as f64 / (1024.0 * 1024.0))
    }
}

/// The account name for a macOS uid, or `None` when the account database has no
/// entry for it.
#[cfg(target_os = "macos")]
fn user_name(uid: u32) -> Option<String> {
    // SAFETY: `getpwuid` returns a pointer into static storage, or null. The
    // name is copied out before any other call can overwrite that storage.
    unsafe {
        let entry = libc::getpwuid(uid);
        if entry.is_null() {
            return None;
        }
        Some(
            std::ffi::CStr::from_ptr((*entry).pw_name)
                .to_string_lossy()
                .into_owned(),
        )
    }
}

/// Whether `word` occurs in `name` with no ASCII letter or digit on either side.
/// `.`, `-`, `_` and the ends of the name are boundaries, so `python3.11`
/// contains `python3` and `obs-studio` contains `obs`, but `obsidian` does not.
fn contains_whole_word(name: &str, word: &str) -> bool {
    name.match_indices(word).any(|(i, _)| {
        let before = name[..i].chars().next_back();
        let after = name[i + word.len()..].chars().next();
        !before.is_some_and(|c| c.is_ascii_alphanumeric())
            && !after.is_some_and(|c| c.is_ascii_alphanumeric())
    })
}

/// The number of logical CPUs to normalise process CPU time against.
///
/// One place, because there were four. Every one of them was correct when it was
/// written, which is exactly how this crate ended up with four parsers for
/// `vm.swapusage` and three copies of one page-size constant.
fn logical_cpu_count() -> Option<f32> {
    std::thread::available_parallelism()
        .ok()
        .map(|n| n.get() as f32)
}

/// Process monitor that combines system and GPU process information
pub struct ProcessMonitor {
    /// GPU collection for GPU process tracking
    gpu_collection: Option<GpuCollection>,
    /// Cache of last update time (for CPU percentage calculation)
    last_update: std::time::Instant,
    /// Previous per-process CPU times for delta-based CPU% calculation
    /// Maps PID -> (cumulative_cpu_time_us, wall_clock_instant)
    prev_cpu_times: HashMap<u32, (u64, std::time::Instant)>,
    /// Number of logical CPUs for normalizing per-process CPU%
    /// The divisor that turns per-process CPU time into a share of total system
    /// capacity, or `None` when the logical CPU count could not be read.
    ///
    /// This was an `f32` with an `unwrap_or(1.0)` written four times over. One is
    /// not a neutral divisor — it is the count of a single-core machine, so a
    /// process saturating one core of this 24-core desktop was published at
    /// `100.0` instead of `4.2`. The absent case now skips normalisation instead
    /// of performing it with an invented denominator, and
    /// [`ProcessMonitor::cpu_percent_is_normalized`] says which happened.
    num_logical_cpus: Option<f32>,
}

impl ProcessMonitor {
    /// Whether [`ProcessInfo::cpu_percent`] is a share of total system capacity.
    ///
    /// False when the logical CPU count could not be read, in which case the
    /// figure is per-core and will exceed 100 for a process using more than one
    /// core. `cpu_percent` is a bare number across many call sites and cannot say
    /// "not normalised", so the statement lives here.
    pub fn cpu_percent_is_normalized(&self) -> bool {
        self.num_logical_cpus.is_some()
    }
    /// Create a new process monitor
    ///
    /// Automatically detects available GPUs for GPU process attribution.
    pub fn new() -> Result<Self> {
        let gpu_collection = GpuCollection::auto_detect().ok();
        let num_logical_cpus = logical_cpu_count();

        Ok(Self {
            gpu_collection,
            last_update: std::time::Instant::now(),
            prev_cpu_times: HashMap::new(),
            num_logical_cpus,
        })
    }

    /// Create a process monitor with a pre-initialized GPU collection
    ///
    /// This is useful when you already have a [`GpuCollection`] instance
    /// and want to reuse it for process monitoring.
    pub fn with_gpus(gpu_collection: GpuCollection) -> Result<Self> {
        let num_logical_cpus = logical_cpu_count();

        Ok(Self {
            gpu_collection: Some(gpu_collection),
            last_update: std::time::Instant::now(),
            prev_cpu_times: HashMap::new(),
            num_logical_cpus,
        })
    }

    /// Create a process monitor without GPU tracking
    pub fn without_gpu() -> Result<Self> {
        let num_logical_cpus = logical_cpu_count();

        Ok(Self {
            gpu_collection: None,
            last_update: std::time::Instant::now(),
            prev_cpu_times: HashMap::new(),
            num_logical_cpus,
        })
    }

    /// Record every process's cumulative CPU time without building the full
    /// listing, so the next [`ProcessMonitor::processes`] call reports CPU% over
    /// the interval since this one.
    ///
    /// Without a previous sample, `processes` can only report each process's
    /// lifetime average -- its CPU time divided by how long it has existed. For
    /// a process started days ago that says almost nothing about now. A caller
    /// that samples once, such as an ontology snapshot, should call this first
    /// and wait before sampling.
    pub fn sample_cpu_times(&mut self) -> Result<()> {
        let now = std::time::Instant::now();
        let procs = self.get_system_processes()?;
        self.prev_cpu_times = procs
            .iter()
            .filter(|p| p.cpu_time_us > 0)
            .map(|p| (p.pid, (p.cpu_time_us, now)))
            .collect();
        Ok(())
    }

    /// Get all running processes with GPU attribution
    pub fn processes(&mut self) -> Result<Vec<ProcessMonitorInfo>> {
        let now = std::time::Instant::now();

        // Get system processes
        let mut system_processes = self.get_system_processes()?;

        // Compute delta-based CPU% from stored previous samples
        let mut new_cpu_times = HashMap::with_capacity(system_processes.len());
        for proc in &mut system_processes {
            // The platform readers fill `cpu_percent` with the process's lifetime
            // average. That is not current usage, so it is cleared here and only a
            // delta against a previous sample sets it. Without one the field is
            // unknown, not the lifetime figure presented as now. This used to keep
            // the lifetime average on the first sample.
            proc.cpu_percent = None;
            if proc.cpu_time_us > 0 {
                if let Some(&(prev_time_us, prev_instant)) = self.prev_cpu_times.get(&proc.pid) {
                    let elapsed = now.duration_since(prev_instant);
                    let elapsed_us = elapsed.as_micros() as f64;
                    if elapsed_us > 0.0 && proc.cpu_time_us >= prev_time_us {
                        let delta_cpu_us = (proc.cpu_time_us - prev_time_us) as f64;
                        // CPU% = (cpu_time_delta / wall_time_delta) * 100 / num_cpus
                        // Normalized to 0-100% of total system capacity (like Task
                        // Manager). Without a core count there is no such share to
                        // report, so the raw per-core figure is left as the platform
                        // gave it rather than divided by a made-up denominator.
                        let share = (delta_cpu_us / elapsed_us) * 100.0;
                        proc.cpu_percent = Some(match self.num_logical_cpus {
                            Some(cpus) => (share / cpus as f64) as f32,
                            None => share as f32,
                        });
                    }
                }
                new_cpu_times.insert(proc.pid, (proc.cpu_time_us, now));
            }
        }
        self.prev_cpu_times = new_cpu_times;

        // Add GPU information if available
        if let Some(ref gpu_collection) = self.gpu_collection {
            // Attribution has run, so every process now has a definite answer:
            // empty until a device claims it. The readers leave `None`, which
            // means it did not run.
            for proc in &mut system_processes {
                proc.gpu_indices = Some(Vec::new());
            }
            self.add_gpu_attribution(&mut system_processes, gpu_collection)?;

            // Reclassify processes after GPU attribution (GPU processes may change category)
            for proc in &mut system_processes {
                if proc.is_gpu_process() == Some(true) {
                    proc.reclassify();
                }
            }
        }

        self.last_update = now;

        Ok(system_processes)
    }

    /// Get processes sorted by CPU usage (descending)
    pub fn processes_by_cpu(&mut self) -> Result<Vec<ProcessMonitorInfo>> {
        let mut procs = self.processes()?;
        procs.sort_by(|a, b| {
            b.cpu_percent
                .partial_cmp(&a.cpu_percent)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        Ok(procs)
    }

    /// Get processes sorted by memory usage (descending)
    pub fn processes_by_memory(&mut self) -> Result<Vec<ProcessMonitorInfo>> {
        let mut procs = self.processes()?;
        procs.sort_by_key(|p| std::cmp::Reverse(p.memory_bytes));
        Ok(procs)
    }

    /// Get processes sorted by GPU memory usage (descending)
    pub fn processes_by_gpu_memory(&mut self) -> Result<Vec<ProcessMonitorInfo>> {
        let mut procs = self.processes()?;
        procs.sort_by_key(|p| std::cmp::Reverse(p.total_gpu_memory_bytes));
        Ok(procs)
    }

    /// Get only GPU-using processes
    pub fn gpu_processes(&mut self) -> Result<Vec<ProcessMonitorInfo>> {
        let procs = self.processes()?;
        Ok(procs
            .into_iter()
            .filter(|p| p.is_gpu_process() == Some(true))
            .collect())
    }

    /// Get process by PID
    pub fn process_by_pid(&mut self, pid: u32) -> Result<Option<ProcessMonitorInfo>> {
        let procs = self.processes()?;
        Ok(procs.into_iter().find(|p| p.pid == pid))
    }

    /// Get processes filtered by category
    pub fn processes_by_category(
        &mut self,
        category: ProcessCategory,
    ) -> Result<Vec<ProcessMonitorInfo>> {
        let procs = self.processes()?;
        Ok(procs
            .into_iter()
            .filter(|p| p.category == category)
            .collect())
    }

    /// Get processes grouped by category
    pub fn processes_grouped_by_category(
        &mut self,
    ) -> Result<HashMap<ProcessCategory, Vec<ProcessMonitorInfo>>> {
        let procs = self.processes()?;
        let mut grouped: HashMap<ProcessCategory, Vec<ProcessMonitorInfo>> = HashMap::new();

        for proc in procs {
            grouped.entry(proc.category).or_default().push(proc);
        }

        Ok(grouped)
    }

    /// Get category statistics (count and total CPU/memory per category)
    pub fn category_stats(&mut self) -> Result<Vec<CategoryStats>> {
        let grouped = self.processes_grouped_by_category()?;
        let mut stats: Vec<CategoryStats> = grouped
            .into_iter()
            .map(|(category, procs)| {
                let count = procs.len();
                // `None` when any member's figure is not yet known.
                let total_cpu: Option<f32> = procs.iter().map(|p| p.cpu_percent).sum();
                let total_memory: u64 = procs.iter().map(|p| p.memory_bytes).sum();
                // Sum what was reported. `None` when nothing in the category
                // reported anything, which is not the same as a category whose
                // processes all measured zero.
                let reported: Vec<u64> = procs
                    .iter()
                    .filter_map(|p| p.total_gpu_memory_bytes)
                    .collect();
                let total_gpu_memory = if reported.is_empty() {
                    None
                } else {
                    Some(reported.iter().sum())
                };
                let gpu_process_count = procs
                    .iter()
                    .filter(|p| p.is_gpu_process() == Some(true))
                    .count();

                CategoryStats {
                    category,
                    process_count: count,
                    gpu_process_count,
                    total_cpu_percent: total_cpu,
                    total_memory_bytes: total_memory,
                    total_gpu_memory_bytes: total_gpu_memory,
                }
            })
            .collect();

        // Sort by total CPU usage descending
        stats.sort_by(|a, b| {
            b.total_cpu_percent
                .partial_cmp(&a.total_cpu_percent)
                .unwrap_or(std::cmp::Ordering::Equal)
        });

        Ok(stats)
    }

    /// Get total number of running processes
    pub fn process_count(&mut self) -> Result<usize> {
        Ok(self.processes()?.len())
    }

    /// Get number of GPU-using processes
    pub fn gpu_process_count(&mut self) -> Result<usize> {
        Ok(self.gpu_processes()?.len())
    }

    /// Get number of detected GPUs, or `None` when GPU detection was not run or
    /// failed. It used to return 0 then, which is a count of a machine with no GPU.
    pub fn gpu_count(&self) -> Option<usize> {
        self.gpu_collection.as_ref().map(|gc| gc.len())
    }

    /// Update process list (refresh data)
    ///
    /// This method triggers a refresh of the internal process cache.
    /// The actual update happens automatically in `processes()`, so this
    /// is primarily for explicit refresh semantics in user code.
    pub fn update(&mut self) -> Result<()> {
        // Refresh by calling processes() and discarding result
        let _ = self.processes()?;
        Ok(())
    }

    // Platform-specific system process enumeration
    #[cfg(target_os = "linux")]
    fn get_system_processes(&self) -> Result<Vec<ProcessMonitorInfo>> {
        linux::enumerate_processes()
    }

    #[cfg(target_os = "windows")]
    fn get_system_processes(&self) -> Result<Vec<ProcessMonitorInfo>> {
        windows_impl::enumerate_processes()
    }

    #[cfg(target_os = "macos")]
    fn get_system_processes(&self) -> Result<Vec<ProcessMonitorInfo>> {
        macos::enumerate_processes()
    }

    /// Add GPU attribution to processes
    fn add_gpu_attribution(
        &self,
        processes: &mut [ProcessMonitorInfo],
        gpu_collection: &GpuCollection,
    ) -> Result<()> {
        // Create a map of PID -> Process for quick lookup
        let mut process_map: HashMap<u32, &mut ProcessMonitorInfo> =
            processes.iter_mut().map(|p| (p.pid, p)).collect();

        // Iterate through each GPU and its processes
        for (gpu_idx, gpu) in gpu_collection.gpus().iter().enumerate() {
            if let Ok(gpu_processes) = gpu.processes() {
                for gpu_proc in gpu_processes {
                    let pid = gpu_proc.pid;
                    // `None` here is NVML declining to report, which is every
                    // process under WDDM. It is not zero bytes.
                    let gpu_mem = gpu_proc.memory_usage;

                    if let Some(proc_info) = process_map.get_mut(&pid) {
                        // Add this GPU to the process's GPU list
                        let indices = proc_info.gpu_indices.get_or_insert_with(Vec::new);
                        if !indices.contains(&gpu_idx) {
                            indices.push(gpu_idx);
                        }

                        // Add GPU memory for this device, if the device gave
                        // one. A process attributed to a GPU that reports no
                        // figure keeps `None`, and stays distinguishable from
                        // one measured at zero.
                        if let Some(bytes) = gpu_mem {
                            proc_info.gpu_memory_per_device.insert(gpu_idx, bytes);
                            proc_info.total_gpu_memory_bytes =
                                Some(proc_info.total_gpu_memory_bytes.unwrap_or(0) + bytes);
                        }

                        // Copy user from GPU process if not already set
                        if proc_info.user.is_none() && !gpu_proc.user.is_empty() {
                            proc_info.user = Some(gpu_proc.user.clone());
                        }

                        // Copy GPU utilization data
                        if gpu_proc.gpu_usage.is_some() {
                            proc_info.gpu_usage_percent = gpu_proc.gpu_usage.map(|u| u as f32);
                        }
                        if gpu_proc.encoder_usage.is_some() {
                            proc_info.encoder_usage_percent =
                                gpu_proc.encoder_usage.map(|u| u as f32);
                        }
                        if gpu_proc.decoder_usage.is_some() {
                            proc_info.decoder_usage_percent =
                                gpu_proc.decoder_usage.map(|u| u as f32);
                        }
                        if gpu_proc.memory_usage_percent.is_some() {
                            proc_info.gpu_memory_percentage =
                                gpu_proc.memory_usage_percent.map(|u| u as f32);
                        }

                        // Update process type based on GPU process type
                        proc_info.gpu_process_type = match gpu_proc.process_type {
                            crate::gpu::GpuProcessType::Graphics => ProcessGpuType::Graphical,
                            crate::gpu::GpuProcessType::Compute => ProcessGpuType::Compute,
                            crate::gpu::GpuProcessType::GraphicsAndCompute => {
                                ProcessGpuType::GraphicalCompute
                            }
                            crate::gpu::GpuProcessType::Unknown => ProcessGpuType::Unknown,
                        };
                    }
                }
            }
        }

        Ok(())
    }

    /// Kill a process by PID
    ///
    /// This method attempts to terminate a process. On Unix systems, it sends SIGTERM
    /// by default, which allows the process to clean up. On Windows, it terminates
    /// the process forcefully.
    ///
    /// # Safety
    ///
    /// Killing processes requires appropriate permissions:
    /// - On Linux/Unix: Must have permission to send signals to the target process
    /// - On Windows: Must have PROCESS_TERMINATE access rights
    ///
    /// # Arguments
    ///
    /// * `pid` - Process ID to terminate
    /// * `force` - If true, use SIGKILL (Unix) or forceful termination (Windows)
    ///
    /// # Examples
    ///
    /// ```no_run
    /// use ironmonitor::{ProcessMonitor, GpuCollection};
    ///
    /// # fn main() -> Result<(), Box<dyn std::error::Error>> {
    /// let gpus = GpuCollection::auto_detect()?;
    /// let mut monitor = ProcessMonitor::with_gpus(gpus)?;
    ///
    /// // Gracefully terminate process 1234
    /// monitor.kill_process(1234, false)?;
    ///
    /// // Force kill process 5678
    /// monitor.kill_process(5678, true)?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn kill_process(&self, pid: u32, force: bool) -> Result<()> {
        #[cfg(target_os = "linux")]
        {
            use std::process::Command;

            let signal = if force { "KILL" } else { "TERM" };
            let status = Command::new("kill")
                .arg(format!("-{}", signal))
                .arg(pid.to_string())
                .status()
                .map_err(IronError::Io)?;

            if !status.success() {
                return Err(IronError::Other(format!(
                    "Failed to kill process {}: {}",
                    pid,
                    status.code().unwrap_or(-1)
                )));
            }

            Ok(())
        }

        #[cfg(target_os = "windows")]
        {
            use windows::Win32::Foundation::CloseHandle;
            use windows::Win32::System::Threading::{
                OpenProcess, TerminateProcess, PROCESS_TERMINATE,
            };

            let _ = force; // Windows always uses forceful termination

            unsafe {
                let handle = OpenProcess(PROCESS_TERMINATE, false, pid).map_err(|e| {
                    IronError::Other(format!("Failed to open process {}: {}", pid, e))
                })?;

                if handle.is_invalid() {
                    return Err(IronError::Other(format!(
                        "Invalid handle for process {}",
                        pid
                    )));
                }

                let result = TerminateProcess(handle, 1);
                let _ = CloseHandle(handle);

                if result.is_err() {
                    return Err(IronError::Other(format!(
                        "Failed to terminate process {}",
                        pid
                    )));
                }

                Ok(())
            }
        }

        #[cfg(target_os = "macos")]
        {
            use std::process::Command;

            let signal = if force { "KILL" } else { "TERM" };
            let status = Command::new("kill")
                .arg(format!("-{}", signal))
                .arg(pid.to_string())
                .status()
                .map_err(IronError::Io)?;

            if !status.success() {
                return Err(IronError::Other(format!(
                    "Failed to kill process {}: {}",
                    pid,
                    status.code().unwrap_or(-1)
                )));
            }

            Ok(())
        }

        #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
        {
            let _ = (pid, force);
            Err(IronError::UnsupportedPlatform(
                "Process termination not supported on this platform".to_string(),
            ))
        }
    }
}

impl Default for ProcessMonitor {
    fn default() -> Self {
        let num_logical_cpus = logical_cpu_count();

        Self::new().unwrap_or_else(|_| Self {
            gpu_collection: None,
            last_update: std::time::Instant::now(),
            prev_cpu_times: HashMap::new(),
            num_logical_cpus,
        })
    }
}

// Linux-specific process enumeration
#[cfg(target_os = "linux")]
mod linux {
    use super::*;
    use std::fs;
    use std::path::Path;

    pub fn enumerate_processes() -> Result<Vec<ProcessMonitorInfo>> {
        let mut processes = Vec::new();

        let proc_dir = Path::new("/proc");
        if !proc_dir.exists() {
            return Err(IronError::UnsupportedPlatform(
                "/proc filesystem not available".to_string(),
            ));
        }

        // Read uptime for CPU calculation
        let uptime = read_uptime()?;

        // Iterate through /proc entries
        for entry in fs::read_dir(proc_dir)? {
            let entry = entry?;
            let filename = entry.file_name();
            let filename_str = filename.to_string_lossy();

            // Check if directory name is a number (PID)
            if let Ok(pid) = filename_str.parse::<u32>() {
                if let Ok(proc_info) = read_process_info(pid, uptime) {
                    processes.push(proc_info);
                }
            }
        }

        Ok(processes)
    }

    pub(super) fn read_uptime() -> Result<f64> {
        let uptime_str = fs::read_to_string("/proc/uptime")?;
        let uptime: f64 = uptime_str
            .split_whitespace()
            .next()
            .ok_or_else(|| IronError::Parse("Invalid uptime format".to_string()))?
            .parse()
            .map_err(|e| IronError::Parse(format!("Failed to parse uptime: {}", e)))?;
        Ok(uptime)
    }

    pub(super) fn read_process_info(pid: u32, uptime: f64) -> Result<ProcessMonitorInfo> {
        let proc_path = format!("/proc/{}", pid);
        let proc_dir = Path::new(&proc_path);

        if !proc_dir.exists() {
            return Err(IronError::DeviceNotFound(format!(
                "Process {} not found",
                pid
            )));
        }

        // Read /proc/[pid]/stat
        let stat_path = format!("{}/stat", proc_path);
        let stat_content = fs::read_to_string(&stat_path)?;

        // Parse stat file (fields documented in proc(5) man page)
        let (name, stat_fields) = parse_stat_line(&stat_content)?;

        if stat_fields.len() < 22 {
            return Err(IronError::Parse(
                "Insufficient fields in stat file".to_string(),
            ));
        }

        // Extract fields (0-indexed after splitting on ')')
        // Reference: proc(5) man page
        // Field 0: state, 1: ppid, 2: pgrp, 3: session, 4: tty_nr,
        // 5: tpgid, 6: flags, 7: minflt, 8: cminflt, 9: majflt,
        // 10: cmajflt, 11: utime, 12: stime, 13: cutime, 14: cstime,
        // 15: priority, 16: nice, 17: num_threads, 18: itrealvalue,
        // 19: starttime, 20: vsize, 21: rss
        // 'U' rather than '?' for an unreadable state: the rest of IronMonitor uses 'U'
        // to mean "not reported", and two different sentinels for one condition
        // means every consumer has to know both.
        let state = stat_fields[0].chars().next().unwrap_or('U');
        // The kernel writes every one of these as a decimal. One that does not
        // parse is a stat line this does not understand, and the process is
        // not reported rather than reported with zero CPU time, zero threads or
        // a start at boot -- which is what `unwrap_or(0)` made of it.
        fn stat_number<T: std::str::FromStr>(fields: &[String], i: usize, what: &str) -> Result<T> {
            fields[i]
                .parse()
                .map_err(|_| IronError::Parse(format!("/proc/<pid>/stat {what}: {:?}", fields[i])))
        }
        let parent_pid: u32 = stat_number(&stat_fields, 1, "ppid")?;
        let utime: u64 = stat_number(&stat_fields, 11, "utime")?;
        let stime: u64 = stat_number(&stat_fields, 12, "stime")?;
        let priority: i32 = stat_number(&stat_fields, 15, "priority")?;
        let num_threads: u32 = stat_number(&stat_fields, 17, "num_threads")?;
        let starttime: u64 = stat_number(&stat_fields, 19, "starttime")?;
        let vsize: u64 = stat_number(&stat_fields, 20, "vsize")?; // virtual memory size in bytes

        // Calculate CPU percentage (lifetime average as fallback for first delta sample)
        let clk_tck = crate::platform::linux::clock_ticks_per_second()
            .ok_or_else(|| IronError::Other("sysconf(_SC_CLK_TCK) returned no tick rate".into()))?;
        let page_size = crate::platform::linux::page_size().ok_or_else(|| {
            IronError::Other("sysconf(_SC_PAGESIZE) returned no page size".into())
        })?;
        let total_ticks = utime + stime;
        let total_time = total_ticks as f64 / clk_tck as f64;
        let seconds_since_boot = uptime;
        // A process younger than the clock's resolution has no lifetime to
        // average over yet; the next sample's delta gives its figure. This
        // floored the age at one second, understating a new process's usage.
        let proc_uptime = seconds_since_boot - (starttime as f64 / clk_tck as f64);
        let cpu_percent =
            (proc_uptime > 0.0).then_some(((total_time / proc_uptime) * 100.0) as f32);

        // Cumulative CPU time in microseconds for delta-based calculation
        let cpu_time_us = total_ticks * 1_000_000 / clk_tck;

        // Calculate start_time as unix timestamp
        // Boot time from /proc/stat's btime field, or approximate from uptime
        let boot_time_secs = std::fs::read_to_string("/proc/stat")
            .ok()
            .and_then(|content| {
                content
                    .lines()
                    .find(|line| line.starts_with("btime "))
                    .and_then(|line| line.split_whitespace().nth(1))
                    .and_then(|s| s.parse::<u64>().ok())
            });
        let process_start_time =
            boot_time_secs.map(|btime| btime + (starttime as f64 / clk_tck as f64) as u64);

        // Read /proc/[pid]/statm for memory: size and resident, in pages.
        //
        // A statm that cannot be read means the process exited after its stat
        // was read, and it is not reported. This used to report it resident in
        // zero bytes, which ranked it as the smallest process on the machine.
        let statm_content = fs::read_to_string(format!("{}/statm", proc_path))?;
        let mut statm = statm_content.split_whitespace().map(str::parse::<u64>);
        let (Some(Ok(size_pages)), Some(Ok(resident_pages))) = (statm.next(), statm.next()) else {
            return Err(IronError::Parse(format!(
                "/proc/{pid}/statm: no size and resident pages in {statm_content:?}"
            )));
        };
        let memory_bytes = resident_pages * page_size;

        // stat's vsize is in bytes; a kernel thread has none, and statm then
        // says the same 0 in pages.
        let virtual_memory_bytes = if vsize > 0 {
            vsize
        } else {
            size_pages * page_size
        };

        // Read /proc/[pid]/io for I/O stats (may require privileges)
        let (io_read_bytes, io_write_bytes) = match fs::read_to_string(format!("{}/io", proc_path))
        {
            Ok(io_content) => {
                let field = |name: &str| {
                    io_content
                        .lines()
                        .find_map(|line| line.strip_prefix(name))
                        .and_then(|v| v.trim().parse().ok())
                };
                (field("read_bytes: "), field("write_bytes: "))
            }
            // Refused for other users' processes without privilege: not read,
            // which is not "did no I/O".
            Err(_) => (None, None),
        };

        // Count file descriptors in /proc/[pid]/fd for handle_count
        let handle_count: Option<u32> = fs::read_dir(format!("{}/fd", proc_path))
            .ok()
            .map(|entries| entries.count() as u32);

        // Try to read user
        let user = read_process_user(pid);

        // Classify the process
        let category = ProcessCategory::classify(&name, user.as_deref(), false);

        Ok(ProcessMonitorInfo {
            pid,
            parent_pid: if parent_pid > 0 {
                Some(parent_pid)
            } else {
                None
            },
            name,
            user,
            category,
            cpu_percent,
            memory_bytes,
            virtual_memory_bytes,
            private_bytes: None,
            thread_count: num_threads,
            handle_count,
            io_read_bytes,
            io_write_bytes,
            start_time: process_start_time,
            gpu_indices: None,
            gpu_memory_per_device: HashMap::new(),
            total_gpu_memory_bytes: None,
            state,
            priority: Some(priority),
            gfx_engine_used: None,
            compute_engine_used: None,
            enc_engine_used: None,
            dec_engine_used: None,
            gpu_usage_percent: None,
            encoder_usage_percent: None,
            decoder_usage_percent: None,
            gpu_process_type: ProcessGpuType::Unknown,
            gpu_memory_percentage: None,
            cpu_time_us,
        })
    }

    fn parse_stat_line(stat: &str) -> Result<(String, Vec<String>)> {
        // Format: pid (name) state ...
        // Name can contain spaces and parentheses, so we need to find the last ')'
        let start = stat
            .find('(')
            .ok_or_else(|| IronError::Parse("No opening parenthesis in stat".to_string()))?;
        let end = stat
            .rfind(')')
            .ok_or_else(|| IronError::Parse("No closing parenthesis in stat".to_string()))?;

        let name = stat[start + 1..end].to_string();
        let rest = &stat[end + 2..]; // Skip ') '

        let fields: Vec<String> = rest.split_whitespace().map(|s| s.to_string()).collect();

        Ok((name, fields))
    }

    fn read_process_user(pid: u32) -> Option<String> {
        // Read UID from /proc/[pid]/status
        let status_path = format!("/proc/{}/status", pid);
        if let Ok(content) = fs::read_to_string(&status_path) {
            for line in content.lines() {
                if line.starts_with("Uid:") {
                    let parts: Vec<&str> = line.split_whitespace().collect();
                    if parts.len() > 1 {
                        // Get real UID (first number after "Uid:")
                        if let Ok(uid) = parts[1].parse::<u32>() {
                            // Try to resolve UID to username
                            return get_username_from_uid(uid);
                        }
                    }
                }
            }
        }
        None
    }

    fn get_username_from_uid(uid: u32) -> Option<String> {
        // Simple approach: read /etc/passwd
        if let Ok(content) = fs::read_to_string("/etc/passwd") {
            for line in content.lines() {
                let parts: Vec<&str> = line.split(':').collect();
                if parts.len() > 2 {
                    if let Ok(line_uid) = parts[2].parse::<u32>() {
                        if line_uid == uid {
                            return Some(parts[0].to_string());
                        }
                    }
                }
            }
        }
        None
    }
}

// Windows-specific process enumeration
#[cfg(target_os = "windows")]
mod windows_impl {
    use super::*;
    use ::windows::Win32::Foundation::CloseHandle;
    use ::windows::Win32::Security::{
        GetTokenInformation, LookupAccountSidW, TokenUser, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER,
    };
    use ::windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    use ::windows::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    use ::windows::Win32::System::Threading::{
        GetPriorityClass, GetProcessHandleCount, GetProcessIoCounters, GetProcessTimes,
        OpenProcess, OpenProcessToken, QueryFullProcessImageNameW, IO_COUNTERS,
        PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use std::ffi::OsString;
    use std::os::windows::ffi::OsStringExt;
    use std::sync::{Mutex, OnceLock};

    /// Cache of per-process attributes that cannot change while a process lives.
    ///
    /// [`get_process_user`] performs `OpenProcess` + `OpenProcessToken` +
    /// `GetTokenInformation` twice + `LookupAccountSidW`. The SID lookup is the
    /// expensive part: it can round-trip to LSA, and on a domain-joined machine to a
    /// domain controller. It was previously executed for every process on every
    /// refresh, which dominated enumeration cost.
    ///
    /// The key includes the process creation time, so a recycled PID is treated as a
    /// distinct process and can never inherit another process's username.
    /// Keyed on (pid, creation_time); the value is the resolved username, or `None`
    /// when the lookup failed for that process.
    type UserCache = Mutex<HashMap<(u32, u64), Option<String>>>;

    static PROCESS_USER_CACHE: OnceLock<UserCache> = OnceLock::new();

    /// Upper bound on cached entries before the cache is dropped wholesale.
    ///
    /// Processes are created and destroyed constantly, so entries go stale by
    /// accumulation rather than by mutation. Rather than tracking liveness, the cache
    /// is simply bounded: the ceiling is far above any realistic process count, so in
    /// practice a clear is rare and only costs one repopulating scan.
    const PROCESS_USER_CACHE_CAP: usize = 4096;

    /// Username for `pid`, memoized against the process creation time.
    fn cached_process_user(pid: u32, creation_100ns: u64) -> Option<String> {
        // A creation time of 0 means GetProcessTimes failed, so there is no stable key
        // to memoize against. Fall through uncached rather than risk a wrong answer.
        if creation_100ns == 0 {
            return get_process_user(pid);
        }

        let cache = PROCESS_USER_CACHE.get_or_init(|| Mutex::new(HashMap::new()));
        let key = (pid, creation_100ns);

        if let Ok(map) = cache.lock() {
            if let Some(hit) = map.get(&key) {
                return hit.clone();
            }
        }

        let user = get_process_user(pid);

        if let Ok(mut map) = cache.lock() {
            if map.len() >= PROCESS_USER_CACHE_CAP {
                map.clear();
            }
            map.insert(key, user.clone());
        }

        user
    }

    /// Get the username of a process by PID
    fn get_process_user(pid: u32) -> Option<String> {
        unsafe {
            // Try with limited access first (works on more processes)
            let process_handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid);

            if let Ok(handle) = process_handle {
                if !handle.is_invalid() {
                    let mut token_handle = ::windows::Win32::Foundation::HANDLE::default();

                    if OpenProcessToken(handle, TOKEN_QUERY, &mut token_handle).is_ok() {
                        // Get token user info size
                        let mut return_length = 0u32;
                        let _ = GetTokenInformation(
                            token_handle,
                            TokenUser,
                            None,
                            0,
                            &mut return_length,
                        );

                        if return_length > 0 {
                            let mut token_info = vec![0u8; return_length as usize];
                            if GetTokenInformation(
                                token_handle,
                                TokenUser,
                                Some(token_info.as_mut_ptr() as *mut _),
                                return_length,
                                &mut return_length,
                            )
                            .is_ok()
                            {
                                let token_user = &*(token_info.as_ptr() as *const TOKEN_USER);

                                // Lookup username from SID
                                let mut name_buf = [0u16; 256];
                                let mut name_len = name_buf.len() as u32;
                                let mut domain_buf = [0u16; 256];
                                let mut domain_len = domain_buf.len() as u32;
                                let mut sid_type = SID_NAME_USE::default();

                                if LookupAccountSidW(
                                    None,
                                    token_user.User.Sid,
                                    ::windows::core::PWSTR(name_buf.as_mut_ptr()),
                                    &mut name_len,
                                    ::windows::core::PWSTR(domain_buf.as_mut_ptr()),
                                    &mut domain_len,
                                    &mut sid_type,
                                )
                                .is_ok()
                                {
                                    let _ = CloseHandle(token_handle);
                                    let _ = CloseHandle(handle);

                                    let name =
                                        String::from_utf16_lossy(&name_buf[..name_len as usize]);
                                    return Some(name);
                                }
                            }
                        }
                        let _ = CloseHandle(token_handle);
                    }
                    let _ = CloseHandle(handle);
                }
            }
        }
        None
    }

    /// Lifetime-average CPU% and Unix start time from a creation time and
    /// cumulative CPU time, the same first-sample figure the handle path
    /// computes from `GetProcessTimes`. `(None, None)` without a creation
    /// time, which used to read as 0%.
    fn lifetime_cpu(creation_100ns: u64, cpu_us: u64) -> (Option<f32>, Option<u64>) {
        const UNIX_EPOCH_DIFF: u64 = 116_444_736_000_000_000;
        if creation_100ns <= UNIX_EPOCH_DIFF {
            return (None, None);
        }
        let start_unix = (creation_100ns - UNIX_EPOCH_DIFF) / 10_000_000;
        let now_ft =
            unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
        let now_100ns = (now_ft.dwHighDateTime as u64) << 32 | (now_ft.dwLowDateTime as u64);
        let uptime_secs = now_100ns.saturating_sub(creation_100ns) as f64 / 10_000_000.0;
        let pct = (uptime_secs > 0.0)
            .then_some(((cpu_us as f64 / 1_000_000.0 / uptime_secs) * 100.0) as f32);
        (pct, Some(start_unix))
    }

    pub fn enumerate_processes() -> Result<Vec<ProcessMonitorInfo>> {
        let mut processes = Vec::new();
        // Memory, handle, I/O and CPU-time figures for every process, including
        // the ones that cannot be opened below. See `system_process_table`.
        let table = crate::platform::windows::system_process_table().unwrap_or_default();

        unsafe {
            // Take a snapshot of all processes
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0).map_err(|e| {
                IronError::Other(format!("Failed to create process snapshot: {}", e))
            })?;

            if snapshot.is_invalid() {
                return Err(IronError::Other("Invalid snapshot handle".to_string()));
            }

            let mut entry = PROCESSENTRY32W {
                dwSize: std::mem::size_of::<PROCESSENTRY32W>() as u32,
                ..Default::default()
            };

            // Get first process
            if Process32FirstW(snapshot, &mut entry).is_err() {
                let _ = CloseHandle(snapshot);
                return Ok(processes);
            }

            // Iterate through all processes
            loop {
                let pid = entry.th32ProcessID;

                // Open with the narrowest right that still satisfies every query
                // below. On Vista and later PROCESS_QUERY_LIMITED_INFORMATION is
                // sufficient for GetProcessTimes, GetProcessMemoryInfo,
                // GetProcessIoCounters, GetPriorityClass, GetProcessHandleCount and
                // QueryFullProcessImageNameW.
                //
                // The previous PROCESS_QUERY_INFORMATION | PROCESS_VM_READ mask asked
                // for strictly more than was needed. That is both slower to grant and
                // outright denied for protected and elevated processes, so those
                // processes were silently dropped from the listing entirely.
                let process_handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid);

                // Whether the full, handle-backed path produced a row. When it does
                // not, a reduced row is emitted from the snapshot entry below.
                let mut emitted = false;

                if let Ok(handle) = process_handle {
                    if !handle.is_invalid() {
                        // Get process name
                        let mut name_buffer = [0u16; 260];
                        let mut name_len = name_buffer.len() as u32;

                        use ::windows::core::PWSTR;
                        let name = if QueryFullProcessImageNameW(
                            handle,
                            ::windows::Win32::System::Threading::PROCESS_NAME_WIN32,
                            PWSTR(name_buffer.as_mut_ptr()),
                            &mut name_len,
                        )
                        .is_ok()
                        {
                            let os_string = OsString::from_wide(&name_buffer[..name_len as usize]);
                            std::path::Path::new(&os_string)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("Unknown")
                                .to_string()
                        } else {
                            // Fallback to executable name from snapshot
                            let null_pos = entry
                                .szExeFile
                                .iter()
                                .position(|&c| c == 0)
                                .unwrap_or(entry.szExeFile.len());
                            String::from_utf16_lossy(&entry.szExeFile[..null_pos])
                        };

                        // Get memory info
                        let mut mem_counters = PROCESS_MEMORY_COUNTERS_EX::default();
                        let table_row = table.get(&pid);
                        let memory = if GetProcessMemoryInfo(
                            handle,
                            std::ptr::addr_of_mut!(mem_counters) as *mut _,
                            std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
                        )
                        .is_ok()
                        {
                            Some((
                                mem_counters.WorkingSetSize as u64,
                                mem_counters.PagefileUsage as u64,
                                mem_counters.PrivateUsage as u64,
                            ))
                        } else {
                            // The handle opened but the query was refused; the
                            // process table has the same figures. With neither,
                            // see `times` below.
                            table_row.map(|r| {
                                (r.working_set_bytes, r.pagefile_usage_bytes, r.private_bytes)
                            })
                        };

                        // Get handle count
                        // Either call may be refused on a handle that opened;
                        // the kernel process table has the same figures.
                        let mut handles: u32 = 0;
                        let handle_count = if GetProcessHandleCount(handle, &mut handles).is_ok() {
                            Some(handles)
                        } else {
                            table_row.map(|r| r.handle_count)
                        };

                        // Get I/O counters
                        let mut io_counters = IO_COUNTERS::default();
                        let (io_read_bytes, io_write_bytes) =
                            if GetProcessIoCounters(handle, &mut io_counters).is_ok() {
                                (
                                    Some(io_counters.ReadTransferCount),
                                    Some(io_counters.WriteTransferCount),
                                )
                            } else {
                                (
                                    table_row.map(|r| r.io_read_bytes),
                                    table_row.map(|r| r.io_write_bytes),
                                )
                            };

                        // Get priority class
                        let priority_class = GetPriorityClass(handle);

                        // Get CPU times
                        let mut creation_time = Default::default();
                        let mut exit_time = Default::default();
                        let mut kernel_time = Default::default();
                        let mut user_time = Default::default();

                        let times = if GetProcessTimes(
                            handle,
                            &mut creation_time,
                            &mut exit_time,
                            &mut kernel_time,
                            &mut user_time,
                        )
                        .is_ok()
                        {
                            // Convert FILETIME (100ns units)
                            let kernel_100ns = (kernel_time.dwHighDateTime as u64) << 32
                                | (kernel_time.dwLowDateTime as u64);
                            let user_100ns = (user_time.dwHighDateTime as u64) << 32
                                | (user_time.dwLowDateTime as u64);

                            // Cumulative CPU time in microseconds for delta-based calculation
                            let cpu_us = (kernel_100ns + user_100ns) / 10;

                            // Convert creation_time FILETIME to Unix timestamp
                            // FILETIME is 100ns intervals since Jan 1, 1601
                            // Unix epoch is Jan 1, 1970 - difference is 116444736000000000 (100ns intervals)
                            let creation_100ns = (creation_time.dwHighDateTime as u64) << 32
                                | (creation_time.dwLowDateTime as u64);
                            let unix_epoch_diff: u64 = 116444736000000000;
                            let start_unix = if creation_100ns > unix_epoch_diff {
                                Some((creation_100ns - unix_epoch_diff) / 10_000_000)
                            } else {
                                None
                            };

                            // Calculate CPU% as lifetime average (fallback for first delta sample)
                            let total_cpu_secs = cpu_us as f64 / 1_000_000.0;

                            // Get current time as FILETIME for uptime calculation
                            let now_ft =
                                windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime(
                                );
                            let now_100ns = (now_ft.dwHighDateTime as u64) << 32
                                | (now_ft.dwLowDateTime as u64);
                            // No lifetime yet (or a clock behind the creation
                            // time): no average, where this assumed one second.
                            let pct = (now_100ns > creation_100ns).then(|| {
                                let uptime_secs =
                                    (now_100ns - creation_100ns) as f64 / 10_000_000.0;
                                ((total_cpu_secs / uptime_secs) * 100.0) as f32
                            });

                            Some((pct, start_unix, cpu_us, creation_100ns))
                        } else {
                            // Refused on a handle that opened: the process
                            // table has the same CPU times. This used to
                            // report the process as never having run.
                            table_row.map(|r| {
                                let cpu_us = (r.user_time_100ns + r.kernel_time_100ns) / 10;
                                let (pct, start) = lifetime_cpu(r.create_time_100ns, cpu_us);
                                (pct, start, cpu_us, r.create_time_100ns)
                            })
                        };

                        // Neither the handle nor the process table had figures:
                        // the process exited between the snapshot and the table.
                        // It is left out rather than listed as using no memory and
                        // no CPU. The reduced path below would find no table row
                        // either, so this moves straight to the next entry.
                        let (
                            Some((memory_bytes, virtual_memory_bytes, private_bytes)),
                            Some((cpu_percent, start_time, cpu_time_us, creation_100ns)),
                        ) = (memory, times)
                        else {
                            let _ = CloseHandle(handle);
                            if Process32NextW(snapshot, &mut entry).is_err() {
                                break;
                            }
                            continue;
                        };

                        // Get user (memoized against the process creation time — the
                        // SID lookup underneath is the single most expensive call in
                        // this loop).
                        let user = cached_process_user(pid, creation_100ns);

                        // Classify the process
                        let category = ProcessCategory::classify(&name, user.as_deref(), false);

                        processes.push(ProcessMonitorInfo {
                            pid,
                            name,
                            user,
                            category,
                            cpu_percent,
                            memory_bytes,
                            gpu_indices: None,
                            gpu_memory_per_device: HashMap::new(),
                            total_gpu_memory_bytes: None,
                            // Windows exposes scheduling state per thread, not per
                            // process. Reporting 'R' here was a guess, not a reading.
                            state: 'U',
                            // `GetPriorityClass` returns 0 when it fails, and 0 is
                            // not a priority class. It was stored as `Some(0)`.
                            priority: (priority_class != 0).then_some(priority_class as i32),
                            gfx_engine_used: None,
                            compute_engine_used: None,
                            enc_engine_used: None,
                            dec_engine_used: None,
                            gpu_usage_percent: None,
                            encoder_usage_percent: None,
                            decoder_usage_percent: None,
                            gpu_process_type: ProcessGpuType::Unknown,
                            gpu_memory_percentage: None,
                            // New Windows-specific fields
                            parent_pid: Some(entry.th32ParentProcessID),
                            virtual_memory_bytes,
                            private_bytes: Some(private_bytes),
                            thread_count: entry.cntThreads,
                            handle_count,
                            io_read_bytes,
                            io_write_bytes,
                            start_time,
                            cpu_time_us,
                        });

                        let _ = CloseHandle(handle);
                        emitted = true;
                    }
                }

                if !emitted {
                    // The process could not be opened — almost always because it runs
                    // as SYSTEM or is protected, and IronMonitor is not elevated.
                    //
                    // Previously such processes were skipped entirely, so an
                    // unelevated run silently omitted every SYSTEM process (System,
                    // smss, csrss, wininit, services, lsass, and most svchost
                    // instances). The process count looked plausible, which made the
                    // omission easy to miss.
                    //
                    // The Toolhelp snapshot entry needs no handle, and neither does
                    // the kernel's process table, which carries memory, handle, I/O
                    // and CPU-time figures for every process.
                    //
                    // These rows used to leave all of those at zero: on the machine
                    // it was found on, 167 of 515 processes -- `dwm.exe`, `lsass.exe`
                    // and `Registry` among them -- reported using no memory, and every
                    // "largest by memory" list was ranked without them. A process
                    // with no table row exited between the two snapshots; it used to
                    // be listed here using no memory and no CPU, and is now left out.
                    let Some(row) = table.get(&pid).copied() else {
                        if Process32NextW(snapshot, &mut entry).is_err() {
                            break;
                        }
                        continue;
                    };
                    let cpu_time_us = (row.user_time_100ns + row.kernel_time_100ns) / 10;
                    let (cpu_percent, start_time) =
                        lifetime_cpu(row.create_time_100ns, cpu_time_us);
                    let null_pos = entry
                        .szExeFile
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(entry.szExeFile.len());
                    let name = String::from_utf16_lossy(&entry.szExeFile[..null_pos]);
                    let category = ProcessCategory::classify(&name, None, false);

                    processes.push(ProcessMonitorInfo {
                        pid,
                        name,
                        // Unknown rather than a guess: attributing these to the current
                        // user would be wrong, and they are usually SYSTEM.
                        user: None,
                        category,
                        cpu_percent,
                        memory_bytes: row.working_set_bytes,
                        gpu_indices: None,
                        gpu_memory_per_device: HashMap::new(),
                        total_gpu_memory_bytes: None,
                        state: 'U',
                        priority: None,
                        gfx_engine_used: None,
                        compute_engine_used: None,
                        enc_engine_used: None,
                        dec_engine_used: None,
                        gpu_usage_percent: None,
                        encoder_usage_percent: None,
                        decoder_usage_percent: None,
                        gpu_process_type: ProcessGpuType::Unknown,
                        gpu_memory_percentage: None,
                        parent_pid: Some(entry.th32ParentProcessID),
                        virtual_memory_bytes: row.pagefile_usage_bytes,
                        private_bytes: Some(row.private_bytes),
                        thread_count: entry.cntThreads,
                        handle_count: Some(row.handle_count),
                        io_read_bytes: Some(row.io_read_bytes),
                        io_write_bytes: Some(row.io_write_bytes),
                        start_time,
                        cpu_time_us,
                    });
                }

                // Move to next process
                if Process32NextW(snapshot, &mut entry).is_err() {
                    break;
                }
            }

            let _ = CloseHandle(snapshot);
        }

        Ok(processes)
    }
}

// macOS-specific process enumeration
#[cfg(target_os = "macos")]
mod macos {
    use super::*;
    use std::ffi::CStr;
    use std::mem;

    // macOS proc_info constants
    const PROC_PIDTASKALLINFO: i32 = 2;
    const PROC_PIDPATHINFO_MAXSIZE: usize = 4096;

    // FFI declarations for libproc
    #[link(name = "proc", kind = "dylib")]
    extern "C" {
        fn proc_listpids(proc_type: u32, type_info: u32, buffer: *mut u8, buffer_size: i32) -> i32;

        fn proc_pidinfo(pid: i32, flavor: i32, arg: u64, buffer: *mut u8, buffer_size: i32) -> i32;

        fn proc_pidpath(pid: i32, buffer: *mut u8, buffer_size: u32) -> i32;
    }

    #[repr(C)]
    struct MachTimebaseInfo {
        numer: u32,
        denom: u32,
    }

    extern "C" {
        fn mach_timebase_info(info: *mut MachTimebaseInfo) -> i32;
    }

    #[repr(C)]
    struct ProcTaskAllInfo {
        pbsd: ProcBsdInfo,
        ptinfo: ProcTaskInfo,
    }

    #[repr(C)]
    struct ProcBsdInfo {
        pbi_flags: u32,
        pbi_status: u32,
        pbi_xstatus: u32,
        pbi_pid: u32,
        pbi_ppid: u32,
        pbi_uid: u32,
        pbi_gid: u32,
        pbi_ruid: u32,
        pbi_rgid: u32,
        pbi_svuid: u32,
        pbi_svgid: u32,
        _pad1: u32,
        pbi_comm: [u8; 16],
        pbi_name: [u8; 32],
        pbi_nfiles: u32,
        pbi_pgid: u32,
        pbi_pjobc: u32,
        e_tdev: u32,
        e_tpgid: u32,
        pbi_nice: i32,
        pbi_start_tvsec: u64,
        pbi_start_tvusec: u64,
    }

    #[repr(C)]
    struct ProcTaskInfo {
        pti_virtual_size: u64,
        pti_resident_size: u64,
        pti_total_user: u64,
        pti_total_system: u64,
        pti_threads_user: u64,
        pti_threads_system: u64,
        pti_policy: i32,
        pti_faults: i32,
        pti_pageins: i32,
        pti_cow_faults: i32,
        pti_messages_sent: i32,
        pti_messages_received: i32,
        pti_syscalls_mach: i32,
        pti_syscalls_unix: i32,
        pti_csw: i32,
        pti_threadnum: i32,
        pti_numrunning: i32,
        pti_priority: i32,
    }

    pub fn enumerate_processes() -> Result<Vec<ProcessMonitorInfo>> {
        let mut processes = Vec::new();

        unsafe {
            // First, get the number of processes
            let num_pids = proc_listpids(1, 0, std::ptr::null_mut(), 0); // PROC_ALL_PIDS = 1
            if num_pids <= 0 {
                return Err(IronError::Other("Failed to get process count".to_string()));
            }

            // `num_pids` is a size in bytes, not a count. The buffer size passed
            // below used to be that figure times four, telling the kernel the
            // buffer was four times the allocation, so processes started between
            // the two calls could be written past its end.
            let mut pid_buffer = vec![0i32; num_pids as usize / mem::size_of::<i32>()];
            let buffer_size = (pid_buffer.len() * mem::size_of::<i32>()) as i32;

            // Get all PIDs
            let actual_size = proc_listpids(
                1, // PROC_ALL_PIDS
                0,
                pid_buffer.as_mut_ptr() as *mut u8,
                buffer_size,
            );

            if actual_size <= 0 {
                return Err(IronError::Other("Failed to list processes".to_string()));
            }

            let num_processes =
                (actual_size as usize / mem::size_of::<i32>()).min(pid_buffer.len());

            // `pti_total_user` and `pti_total_system` are mach absolute time:
            // nanoseconds on Intel, timebase ticks (24 MHz, 125/3 ns each) on
            // Apple silicon. They were read as microseconds, a CPU time a
            // thousand times too large on Intel and about 24 times on Apple
            // silicon, and a lifetime CPU percentage scaled the same way.
            let mut timebase = MachTimebaseInfo { numer: 0, denom: 0 };
            if mach_timebase_info(&mut timebase) != 0 || timebase.denom == 0 {
                return Err(IronError::Other(
                    "mach_timebase_info gave no timebase to convert CPU time".to_string(),
                ));
            }
            let mach_to_us = |t: u64| {
                (t as u128 * timebase.numer as u128 / timebase.denom as u128 / 1_000) as u64
            };

            // Iterate through each PID
            for &pid in &pid_buffer[..num_processes] {
                if pid <= 0 {
                    continue;
                }

                // Get process info
                let mut task_info: ProcTaskAllInfo = mem::zeroed();
                let info_size = proc_pidinfo(
                    pid,
                    PROC_PIDTASKALLINFO,
                    0,
                    &mut task_info as *mut _ as *mut u8,
                    mem::size_of::<ProcTaskAllInfo>() as i32,
                );

                if info_size <= 0 {
                    continue; // Process may have exited
                }

                // Get process path
                let mut path_buffer = [0u8; PROC_PIDPATHINFO_MAXSIZE];
                let path_len = proc_pidpath(
                    pid,
                    path_buffer.as_mut_ptr(),
                    PROC_PIDPATHINFO_MAXSIZE as u32,
                );

                let name = if path_len > 0 {
                    // Extract filename from path
                    let path_slice = &path_buffer[..path_len as usize];
                    if let Ok(path_str) = CStr::from_bytes_until_nul(path_slice)
                        .map(|c| c.to_string_lossy().to_string())
                    {
                        std::path::Path::new(&path_str)
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("Unknown")
                            .to_string()
                    } else {
                        // Fallback to comm name
                        let null_pos = task_info
                            .pbsd
                            .pbi_comm
                            .iter()
                            .position(|&c| c == 0)
                            .unwrap_or(task_info.pbsd.pbi_comm.len());
                        String::from_utf8_lossy(&task_info.pbsd.pbi_comm[..null_pos]).to_string()
                    }
                } else {
                    // Use process name from pbsd info
                    let null_pos = task_info
                        .pbsd
                        .pbi_comm
                        .iter()
                        .position(|&c| c == 0)
                        .unwrap_or(task_info.pbsd.pbi_comm.len());
                    String::from_utf8_lossy(&task_info.pbsd.pbi_comm[..null_pos]).to_string()
                };

                // Cumulative CPU time in microseconds for delta-based calculation
                let cpu_time_us =
                    mach_to_us(task_info.ptinfo.pti_total_user + task_info.ptinfo.pti_total_system);

                // Calculate CPU% as lifetime average (fallback for first delta sample)
                let process_start_secs = task_info.pbsd.pbi_start_tvsec;
                // A process started within the current second has no lifetime
                // to average over at this resolution; this assumed one second.
                let now_secs = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .ok()
                    .map(|d| d.as_secs());
                let total_cpu_secs = cpu_time_us as f64 / 1_000_000.0;
                let cpu_percent = now_secs.filter(|&now| now > process_start_secs).map(|now| {
                    ((total_cpu_secs / (now - process_start_secs) as f64) * 100.0) as f32
                });

                // Status mapping, to the state letters the struct documents. SSTOP
                // is stopped (`T`). It used to be mapped through the word "Stopped"
                // and then its first letter, which is `S`, sleeping.
                let state = match task_info.pbsd.pbi_status {
                    1 => 'I', // SIDL: being created, or idle
                    2 => 'R', // SRUN
                    3 => 'S', // SSLEEP
                    4 => 'T', // SSTOP
                    5 => 'Z', // SZOMB
                    _ => 'U',
                };

                // The uid is a number. The name comes from the account database,
                // or is `None` when there is no such account. It used to be the
                // number itself, so `root` was never recognised as root.
                let user = user_name(task_info.pbsd.pbi_uid);
                let category = ProcessCategory::classify(&name, user.as_deref(), false);

                processes.push(ProcessMonitorInfo {
                    pid: pid as u32,
                    parent_pid: Some(task_info.pbsd.pbi_ppid),
                    name,
                    user,
                    category,
                    cpu_percent,
                    memory_bytes: task_info.ptinfo.pti_resident_size,
                    virtual_memory_bytes: task_info.ptinfo.pti_virtual_size,
                    private_bytes: None,
                    thread_count: task_info.ptinfo.pti_threadnum as u32,
                    // None of the three is read here; `proc_pid_rusage`
                    // carries disk I/O and is the place to start.
                    handle_count: None,
                    io_read_bytes: None,
                    io_write_bytes: None,
                    start_time: Some(task_info.pbsd.pbi_start_tvsec),
                    gpu_indices: None,
                    gpu_memory_per_device: HashMap::new(),
                    total_gpu_memory_bytes: None,
                    state,
                    priority: Some(task_info.ptinfo.pti_priority),
                    gfx_engine_used: None,
                    compute_engine_used: None,
                    enc_engine_used: None,
                    dec_engine_used: None,
                    gpu_usage_percent: None,
                    encoder_usage_percent: None,
                    decoder_usage_percent: None,
                    gpu_process_type: ProcessGpuType::Unknown,
                    gpu_memory_percentage: None,
                    cpu_time_us,
                });
            }
        }

        Ok(processes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A process whose `/proc/<pid>/io` is refused has not done no I/O.
    ///
    /// Unprivileged, init's counters are unreadable, and the reader recorded
    /// them as zero bytes read and written. Its own process is readable, so
    /// the same reader must return figures there.
    #[cfg(target_os = "linux")]
    #[test]
    fn unreadable_io_counters_are_not_zero_io() {
        let uptime = linux::read_uptime().expect("uptime");
        let own = linux::read_process_info(std::process::id(), uptime).expect("own process");
        assert!(
            own.io_read_bytes.is_some(),
            "this process's own counters are readable"
        );
        assert!(own.handle_count.is_some());

        if unsafe { libc::geteuid() } != 0 {
            let init = linux::read_process_info(1, uptime).expect("pid 1");
            if std::fs::read_to_string("/proc/1/io").is_err() {
                assert_eq!(
                    init.io_read_bytes, None,
                    "refused counters read as a figure"
                );
                assert_eq!(init.io_write_bytes, None);
            }
        }
    }

    /// A process that cannot be opened still has a working set, and the
    /// enumeration must report it.
    ///
    /// Unelevated, those rows were emitted with memory at zero: 167 of 515
    /// processes on the machine this was found on, `dwm.exe` and `lsass.exe`
    /// among them. The kernel process table reads them without a handle, so any
    /// process it reports as holding real memory must not be listed with none.
    /// A working set can legitimately be zero -- an idle process whose pages
    /// were trimmed -- so the check applies only above 8 MiB.
    #[cfg(target_os = "windows")]
    #[test]
    fn processes_that_cannot_be_opened_still_report_their_memory() {
        let table = crate::platform::windows::system_process_table().expect("process table");
        let procs = windows_impl::enumerate_processes().expect("processes");
        let missing: Vec<String> = procs
            .iter()
            .filter(|p| p.memory_bytes == 0)
            .filter(|p| {
                table
                    .get(&p.pid)
                    .is_some_and(|r| r.working_set_bytes >= 8 << 20)
            })
            .map(|p| format!("{} {}", p.pid, p.name))
            .collect();
        assert!(
            missing.is_empty(),
            "reported with no memory, though the kernel says otherwise: {missing:?}"
        );
    }

    /// Protected system processes must appear in the listing.
    ///
    /// `csrss.exe` and `wininit.exe` run as protected processes: `OpenProcess` with
    /// `PROCESS_VM_READ` is denied for them even from an elevated context. The
    /// enumeration loop only emits a process when the open succeeds, so requesting
    /// that right silently dropped every protected process from the results.
    /// Narrowing the mask to `PROCESS_QUERY_LIMITED_INFORMATION` both restores them
    /// and removes the failed-open cost.
    #[cfg(target_os = "windows")]
    #[test]
    fn enumeration_includes_protected_system_processes() {
        let mut monitor = match ProcessMonitor::new() {
            Ok(m) => m,
            Err(e) => {
                eprintln!("skipping: ProcessMonitor unavailable: {e}");
                return;
            }
        };

        let processes = monitor.processes().expect("enumeration should succeed");
        assert!(
            processes.len() > 20,
            "implausibly short process listing: {}",
            processes.len()
        );

        let names: Vec<String> = processes.iter().map(|p| p.name.to_lowercase()).collect();
        for protected in ["csrss.exe", "wininit.exe"] {
            assert!(
                names.iter().any(|n| n == protected),
                "protected process {protected} missing; OpenProcess is requesting more \
                 access than it needs. Present: {} processes",
                processes.len()
            );
        }
    }

    /// The username memoization must not leak one process's identity to another.
    ///
    /// Windows recycles PIDs aggressively, so the cache is keyed on
    /// (pid, creation_time) rather than pid alone.
    #[cfg(target_os = "windows")]
    #[test]
    fn repeated_enumeration_is_stable_and_consistent() {
        let mut monitor = match ProcessMonitor::new() {
            Ok(m) => m,
            Err(e) => {
                eprintln!("skipping: ProcessMonitor unavailable: {e}");
                return;
            }
        };

        let first = monitor.processes().expect("first enumeration");
        let second = monitor
            .processes()
            .expect("second enumeration (cache warm)");

        // The invariant under test is that a PID never reports one *identity* and
        // then a different one — that would mean the memoization handed back another
        // process's user.
        //
        // Some -> None is not that bug: it happens when a process becomes unopenable
        // between scans (usually because it is exiting), and the reduced
        // snapshot-only row legitimately carries no user. Only compare when both
        // scans actually resolved a name.
        let by_pid: HashMap<u32, Option<String>> =
            first.iter().map(|p| (p.pid, p.user.clone())).collect();

        for proc in &second {
            let (Some(Some(previous)), Some(current)) = (by_pid.get(&proc.pid), proc.user.as_ref())
            else {
                continue;
            };
            assert_eq!(
                previous, current,
                "pid {} reported user {:?} then {:?}; the username cache returned \
                 another process's identity",
                proc.pid, previous, current
            );
        }
    }

    fn make_test_process() -> ProcessMonitorInfo {
        ProcessMonitorInfo {
            pid: 1234,
            parent_pid: Some(1),
            name: "test_process".to_string(),
            user: Some("testuser".to_string()),
            category: ProcessCategory::Unknown,
            cpu_percent: Some(25.5),
            memory_bytes: 1024 * 1024 * 512,
            virtual_memory_bytes: 1024 * 1024 * 1024,
            private_bytes: Some(1024 * 1024 * 256),
            thread_count: 4,
            handle_count: Some(100),
            io_read_bytes: Some(0),
            io_write_bytes: Some(0),
            start_time: None,
            gpu_indices: Some(vec![]),
            gpu_memory_per_device: HashMap::new(),
            total_gpu_memory_bytes: None,
            state: 'R',
            priority: Some(0),
            gfx_engine_used: None,
            compute_engine_used: None,
            enc_engine_used: None,
            dec_engine_used: None,
            gpu_usage_percent: None,
            encoder_usage_percent: None,
            decoder_usage_percent: None,
            gpu_process_type: ProcessGpuType::Unknown,
            cpu_time_us: 0,
            gpu_memory_percentage: None,
        }
    }

    #[test]
    fn test_classify_system() {
        assert_eq!(
            ProcessCategory::classify("systemd", None, false),
            ProcessCategory::System
        );
    }

    #[test]
    fn test_classify_browser() {
        assert_eq!(
            ProcessCategory::classify("firefox", None, false),
            ProcessCategory::Browser
        );
        assert_eq!(
            ProcessCategory::classify("chrome", None, false),
            ProcessCategory::Browser
        );
    }

    #[test]
    fn test_classify_development() {
        assert_eq!(
            ProcessCategory::classify("cargo", None, false),
            ProcessCategory::Development
        );
        assert_eq!(
            ProcessCategory::classify("rustc", None, false),
            ProcessCategory::Development
        );
    }

    #[test]
    fn test_classify_ai_ml_gpu() {
        assert_eq!(
            ProcessCategory::classify("python", None, true),
            ProcessCategory::AiMl
        );
        assert_eq!(
            ProcessCategory::classify("ollama", None, true),
            ProcessCategory::AiMl
        );
    }

    #[test]
    fn test_classify_gpu_gaming() {
        assert_eq!(
            ProcessCategory::classify("steam", None, true),
            ProcessCategory::Gaming
        );
    }

    /// A name nothing recognises, holding a GPU context, is still separated
    /// out — but only after the name categories have had their turn.
    #[test]
    fn test_classify_gpu_generic() {
        assert_eq!(
            ProcessCategory::classify("someapp", None, true),
            ProcessCategory::GpuCompute
        );
    }

    /// A browser holding a GPU context is a browser.
    ///
    /// Every windowed application on Windows holds one, so this branch used to
    /// report 24 processes as "GPU Compute" — WindowsTerminal.exe, brave.exe
    /// and Code.exe among them, all of which `nvidia-smi` labels `C+G` with
    /// `[N/A]` memory. A GPU context is not evidence of a GPU workload.
    #[test]
    fn a_gpu_context_does_not_override_what_a_process_is() {
        for (name, want) in [
            ("brave.exe", ProcessCategory::Browser),
            ("Code.exe", ProcessCategory::Development),
        ] {
            assert_eq!(
                ProcessCategory::classify(name, None, true),
                want,
                "{name} holds a GPU context and is still a {want:?}"
            );
            assert_eq!(
                ProcessCategory::classify(name, None, false),
                want,
                "{name} classifies the same either way"
            );
        }

        // The evidence-backed branches are untouched: a GPU context plus one of
        // these names is a real signal.
        assert_eq!(
            ProcessCategory::classify("python", None, true),
            ProcessCategory::AiMl
        );
        assert_eq!(
            ProcessCategory::classify("steam", None, true),
            ProcessCategory::Gaming
        );
    }

    #[test]
    fn test_classify_service() {
        assert_eq!(
            ProcessCategory::classify("sshd", None, false),
            ProcessCategory::Service
        );
    }

    #[test]
    fn test_classify_media() {
        assert_eq!(
            ProcessCategory::classify("vlc", None, false),
            ProcessCategory::Media
        );
    }

    /// A pattern counts only as a whole word. `obs` is the OBS recorder, and
    /// the same letters inside `obsidian` are a notes app.
    #[test]
    fn a_pattern_inside_a_longer_word_does_not_classify_the_process() {
        assert_eq!(
            ProcessCategory::classify("obsidian", None, false),
            ProcessCategory::Productivity
        );
        assert_eq!(
            ProcessCategory::classify("obs-studio", None, false),
            ProcessCategory::Media
        );
        assert_eq!(
            ProcessCategory::classify("python3.11", None, false),
            ProcessCategory::AiMl
        );
    }

    #[test]
    fn test_classify_unknown() {
        assert_eq!(
            ProcessCategory::classify("xyzzy_unknown_proc", None, false),
            ProcessCategory::Unknown
        );
    }

    #[test]
    fn test_classify_case_insensitive() {
        assert_eq!(
            ProcessCategory::classify("Firefox", None, false),
            ProcessCategory::Browser
        );
        assert_eq!(
            ProcessCategory::classify("CHROME", None, false),
            ProcessCategory::Browser
        );
    }

    #[test]
    fn test_memory_mb() {
        let p = make_test_process();
        assert!((p.memory_mb() - 512.0).abs() < 0.01);
    }

    #[test]
    fn test_cpu_usage() {
        let p = make_test_process();
        assert!((p.cpu_usage().unwrap() - 25.5).abs() < 0.01);
    }

    #[test]
    fn test_is_gpu_process() {
        let mut p = make_test_process();
        assert_eq!(p.is_gpu_process(), Some(false));
        p.gpu_indices.get_or_insert_with(Vec::new).push(0);
        assert_eq!(p.is_gpu_process(), Some(true));

        // Attribution that never ran is unknown, not "no GPU".
        p.gpu_indices = None;
        assert_eq!(p.is_gpu_process(), None);
        assert_eq!(p.gpu_count(), None);
    }

    /// Without a GPU collection, attribution never runs, so every process reports
    /// its GPU use as unknown rather than as none.
    #[test]
    fn a_monitor_without_gpus_reports_gpu_use_as_unknown() {
        let mut monitor = ProcessMonitor::without_gpu().unwrap();
        let procs = monitor.processes().unwrap();
        assert!(!procs.is_empty());
        assert!(procs.iter().all(|p| p.gpu_indices.is_none()));
        assert!(procs.iter().all(|p| p.is_gpu_process().is_none()));
    }

    /// A process no device reported memory for reads back as unknown, and a
    /// process measured at zero reads back as zero. NVML declines to report at
    /// all under WDDM, so on Windows the first case is every process.
    #[test]
    fn test_gpu_memory_mb() {
        let mut p = make_test_process();
        assert_eq!(p.gpu_memory_mb(), None, "nothing reported is not zero MB");

        p.total_gpu_memory_bytes = Some(0);
        assert_eq!(
            p.gpu_memory_mb(),
            Some(0.0),
            "a device reporting zero is a measurement"
        );

        p.total_gpu_memory_bytes = Some(1024 * 1024 * 256);
        assert!((p.gpu_memory_mb().expect("reported") - 256.0).abs() < 0.01);
    }

    #[test]
    fn test_reclassify() {
        let mut p = make_test_process();
        p.name = "firefox".to_string();
        p.reclassify();
        assert_eq!(p.category, ProcessCategory::Browser);
    }

    #[test]
    fn test_process_gpu_type_from_engine_usage() {
        assert_eq!(
            ProcessGpuType::from_engine_usage(100, 0),
            ProcessGpuType::Graphical
        );
        assert_eq!(
            ProcessGpuType::from_engine_usage(0, 100),
            ProcessGpuType::Compute
        );
        assert_eq!(
            ProcessGpuType::from_engine_usage(100, 100),
            ProcessGpuType::GraphicalCompute
        );
        assert_eq!(
            ProcessGpuType::from_engine_usage(0, 0),
            ProcessGpuType::Unknown
        );
    }

    #[test]
    fn test_process_gpu_type_display() {
        assert_eq!(format!("{}", ProcessGpuType::Graphical), "Graphics");
        assert_eq!(format!("{}", ProcessGpuType::Compute), "Compute");
        assert_eq!(
            format!("{}", ProcessGpuType::GraphicalCompute),
            "Gfx+Compute"
        );
        assert_eq!(format!("{}", ProcessGpuType::Unknown), "Unknown");
    }

    #[test]
    fn test_category_display_name() {
        assert_eq!(ProcessCategory::System.display_name(), "System");
        assert_eq!(ProcessCategory::Browser.display_name(), "Browsers");
        assert_eq!(ProcessCategory::AiMl.display_name(), "AI/ML");
        assert_eq!(ProcessCategory::GpuCompute.display_name(), "Using GPU");
    }

    #[test]
    fn test_category_icon() {
        assert!(!ProcessCategory::System.icon().is_empty());
        assert!(!ProcessCategory::Browser.icon().is_empty());
        assert!(!ProcessCategory::Unknown.icon().is_empty());
    }

    #[test]
    fn test_category_all_unique() {
        let all = ProcessCategory::all();
        let unique: std::collections::HashSet<_> = all.iter().collect();
        assert_eq!(all.len(), unique.len());
    }

    #[test]
    fn test_process_gpu_count() {
        let mut p = make_test_process();
        assert_eq!(p.gpu_count(), Some(0));
        p.gpu_indices = Some(vec![0, 1]);
        assert_eq!(p.gpu_count(), Some(2));
    }

    #[test]
    fn test_process_category_default() {
        assert_eq!(ProcessCategory::default(), ProcessCategory::Unknown);
    }
}

#[cfg(test)]
mod cpu_normalisation_tests {
    use super::*;

    /// The divisor is read once, in one place. Four copies of this expression
    /// existed; the risk a shared helper removes is that a later fix reaches
    /// only the copy in front of whoever is looking.
    #[test]
    fn the_logical_cpu_count_is_read_from_one_place() {
        // On every platform this crate builds for, the count is readable.
        let count = logical_cpu_count().expect("available_parallelism answers here");
        assert!(count >= 1.0, "a machine has at least one logical CPU");
        assert_eq!(
            count,
            std::thread::available_parallelism().unwrap().get() as f32
        );
    }

    /// A normalised percentage is a share of the whole machine; an
    /// un-normalised one is a share of one core. The accessor is the only way a
    /// consumer can tell, because `cpu_percent` carries only the number.
    #[test]
    fn a_monitor_that_read_the_core_count_reports_normalised_percentages() {
        let monitor = ProcessMonitor::new().expect("process monitor constructs here");
        assert_eq!(
            monitor.cpu_percent_is_normalized(),
            monitor.num_logical_cpus.is_some(),
            "the accessor must describe the divisor that was actually used"
        );
        // This machine can read its core count, so the figures are shares of it.
        assert!(monitor.cpu_percent_is_normalized());
    }

    /// The property that a fallback of `1.0` violated: normalising by one is
    /// indistinguishable from not normalising, so a saturated core reads as a
    /// saturated machine.
    #[test]
    fn one_is_not_a_neutral_divisor() {
        let saturated_single_core = 100.0_f32;
        let cpus = logical_cpu_count().unwrap();
        if cpus > 1.0 {
            assert!(
                saturated_single_core / cpus < saturated_single_core,
                "dividing by the real count must change the answer, which is \
                 why falling back to 1.0 was a fabrication rather than a no-op"
            );
        }
    }
}
