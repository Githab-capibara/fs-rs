//! Discovery of the local accelerators and selection of the inference backend.
//!
//! The decision model must run on the fastest accelerator available, without
//! competing with an unrelated service for the device. This module inspects
//! the machine, reports which accelerators exist, which processes hold them,
//! and which backend the runtime should use for a given preference order.
//!
//! The measurement and the decision are kept apart. This module answers
//! "what is on the machine and how much memory does it have left", and
//! [`crate::placement`] answers "where does the model run" — the rule of
//! Algorithm GPU-1, which needs a memory that this module reports.

use std::process::Command;

use fsrs_core::GpuPreference;

/// Kind of accelerator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Accelerator {
    /// Discrete NVIDIA GPU.
    Nvidia,
    /// Integrated Intel GPU.
    Intel,
    /// Plain CPU execution.
    Cpu,
}

impl Accelerator {
    /// Human readable name.
    pub fn label(self) -> &'static str {
        match self {
            Accelerator::Nvidia => "NVIDIA GPU",
            Accelerator::Intel => "Intel GPU",
            Accelerator::Cpu => "CPU",
        }
    }
}

/// Inference backend the Foq runtime should use.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Backend {
    /// CUDA backend of the shipped runtime.
    Cuda,
    /// Vulkan backend, requires a Vulkan build of the runtime.
    Vulkan,
    /// CPU kernels only.
    Cpu,
}

impl Backend {
    /// Number of layers offloaded to the accelerator.
    ///
    /// `99` means "all layers"; the CPU backend keeps every layer on the CPU.
    pub fn gpu_layers(self) -> i64 {
        match self {
            Backend::Cuda | Backend::Vulkan => 99,
            Backend::Cpu => 0,
        }
    }

    /// Value of `CUDA_VISIBLE_DEVICES` for this backend.
    ///
    /// `None` means the variable must not be set, so that every visible device
    /// stays visible to the runtime.
    pub fn visible_devices(self) -> Option<&'static str> {
        match self {
            Backend::Cuda => Some("0"),
            Backend::Vulkan | Backend::Cpu => None,
        }
    }

    /// Human readable name.
    pub fn label(self) -> &'static str {
        match self {
            Backend::Cuda => "CUDA",
            Backend::Vulkan => "Vulkan",
            Backend::Cpu => "CPU",
        }
    }
}

/// One accelerator found on the machine.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AcceleratorInfo {
    /// Kind of the accelerator.
    pub kind: Accelerator,
    /// Index inside its own family.
    pub index: usize,
    /// Device name as reported by the driver.
    pub name: String,
    /// Universally unique identifier of the device.
    ///
    /// The processes that hold memory are reported by their UUID, so the
    /// memory of a machine with two cards is attributed to the right one.
    pub uuid: String,
    /// Total memory in megabytes, `0` when unknown.
    pub memory_total_mb: u64,
    /// Memory currently held on the device, in megabytes.
    ///
    /// The number includes the memory of the process that serves the decision
    /// model: that memory is taken again by a restart, so it is not counted as
    /// an occupation by a foreign program. See [`crate::placement::Ownership`].
    pub memory_used_mb: u64,
}

impl AcceleratorInfo {
    /// The memory that nobody holds on the device, in megabytes.
    pub fn free_memory_mb(&self) -> u64 {
        self.memory_total_mb.saturating_sub(self.memory_used_mb)
    }
}

/// A process that currently holds the accelerator.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AcceleratorProcess {
    /// Process id.
    pub pid: u32,
    /// Process name, when the driver reported one.
    pub name: String,
    /// Memory used by the process, in megabytes.
    pub used_memory_mb: u64,
    /// UUID of the device the process holds, when the driver reported it.
    pub gpu_uuid: Option<String>,
}

impl AcceleratorProcess {
    /// Whether the process holds `device`.
    pub fn holds(&self, device: &AcceleratorInfo) -> bool {
        match &self.gpu_uuid {
            Some(uuid) => uuid == &device.uuid,
            // A driver that does not report the device of a process leaves one
            // device to attribute it to, which is the common case of a machine
            // with a single card.
            None => device.kind == Accelerator::Nvidia,
        }
    }
}

/// Complete picture of the accelerators of the machine.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AcceleratorInventory {
    /// NVIDIA devices, in driver order.
    pub nvidia: Vec<AcceleratorInfo>,
    /// Intel devices.
    pub intel: Vec<AcceleratorInfo>,
    /// Processes currently holding an NVIDIA device.
    pub busy_processes: Vec<AcceleratorProcess>,
    /// Whether the memory of the NVIDIA devices was measured.
    ///
    /// `nvidia-smi` answers through NVML, and a machine whose userspace driver
    /// does not match its kernel module fails to initialise it — while the CUDA
    /// runtime of the same machine works, because it never opens NVML. A card
    /// that exists without a measurement is reported by the kernel instead, and
    /// this flag says that its memory is unknown rather than empty.
    pub memory_measured: bool,
}

impl AcceleratorInventory {
    /// All accelerators, NVIDIA first.
    pub fn all(&self) -> Vec<&AcceleratorInfo> {
        self.nvidia.iter().chain(self.intel.iter()).collect()
    }

    /// The preferred NVIDIA device, if any.
    pub fn primary_nvidia(&self) -> Option<&AcceleratorInfo> {
        self.nvidia.first()
    }

    /// Whether another process holds the accelerator.
    ///
    /// A foreign process that holds the device does not block the model by
    /// itself: what matters is the memory that is left. A game that holds
    /// 3500 MiB of a card with 4 GiB leaves no room for the model, and a game
    /// that holds 500 MiB leaves all the room the model needs. The number is
    /// what [`crate::placement::Placement::decide`] compares.
    pub fn is_busy(&self) -> bool {
        !self.busy_processes.is_empty()
    }

    /// A short description of the processes holding the accelerator.
    pub fn busy_summary(&self) -> String {
        if self.busy_processes.is_empty() {
            return "no process holds the GPU".to_string();
        }
        self.busy_processes
            .iter()
            .map(|process| {
                format!(
                    "pid {} ({}, {} MiB)",
                    process.pid, process.name, process.used_memory_mb
                )
            })
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// The memory that the processes kept by `filter` hold on `device`.
    ///
    /// The memory of the device itself is the number that matters for the
    /// placement — a driver that does not answer the question about the
    /// processes would otherwise report a full device as an empty one. The
    /// processes are what explains the number.
    pub fn held_memory_mb(
        &self,
        device: &AcceleratorInfo,
        filter: impl Fn(&AcceleratorProcess) -> bool,
    ) -> u64 {
        self.busy_processes
            .iter()
            .filter(|process| process.holds(device) && filter(process))
            .map(|process| process.used_memory_mb)
            .sum()
    }

    /// The processes that hold `device` and that `filter` keeps.
    pub fn holders(
        &self,
        device: &AcceleratorInfo,
        filter: impl Fn(&AcceleratorProcess) -> bool,
    ) -> Vec<AcceleratorProcess> {
        self.busy_processes
            .iter()
            .filter(|process| process.holds(device) && filter(process))
            .cloned()
            .collect()
    }

    /// Choose the backend that satisfies the preference order.
    ///
    /// The first preference that matches an available accelerator wins; the
    /// CPU is used when no accelerator is available. The memory of the device
    /// is part of the choice: a device that cannot hold the whole model is not
    /// chosen at all, which is what
    /// [`crate::placement::Placement::decide`] implements in full.
    pub fn select_backend(&self, preference: &[GpuPreference]) -> Backend {
        crate::placement::Placement::decide(
            self,
            preference,
            crate::placement::ModelFootprint::foq_decision(),
            crate::placement::Ownership::none(),
        )
        .backend
    }
}

/// Inspect the machine for accelerators and for processes holding them.
pub fn detect() -> AcceleratorInventory {
    let mut nvidia = detect_nvidia();
    // A machine whose NVML does not initialise still has a card, and the CUDA
    // runtime of that machine still uses it. The kernel knows the card: read
    // it there, and say that its memory is unknown.
    let memory_measured = !nvidia.is_empty() && nvidia.iter().all(|d| d.memory_total_mb > 0);
    if nvidia.is_empty() {
        nvidia = detect_nvidia_from_kernel();
    }
    AcceleratorInventory {
        nvidia,
        intel: detect_intel(),
        busy_processes: detect_nvidia_processes(),
        memory_measured,
    }
}

/// Query the NVIDIA driver for the list of devices.
///
/// The fields are asked in a fixed order, and the answer is parsed from both
/// ends: a device name may hold a comma, so the first field and the two
/// numbers are taken first and the name is what remains.
fn detect_nvidia() -> Vec<AcceleratorInfo> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-gpu=index,uuid,name,memory.total,memory.used",
            "--format=csv,noheader,nounits",
        ])
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(parse_nvidia_device)
        .collect()
}

/// Read the NVIDIA devices from the kernel module.
///
/// `/proc/driver/nvidia/gpus/<bus>/information` reports the model, the UUID
/// and the minor number of every card the module drives, and nothing about
/// memory. A card read that way is known to exist, and its memory is unknown.
fn detect_nvidia_from_kernel() -> Vec<AcceleratorInfo> {
    let Ok(entries) = std::fs::read_dir("/proc/driver/nvidia/gpus") else {
        return Vec::new();
    };
    let mut devices: Vec<AcceleratorInfo> = entries
        .filter_map(|entry| {
            let path = entry.ok()?.path().join("information");
            let text = std::fs::read_to_string(path).ok()?;
            parse_kernel_gpu(&text)
        })
        .collect();
    devices.sort_by_key(|device| device.index);
    devices
}

/// Parse one line of the answer about the devices.
fn parse_nvidia_device(line: &str) -> Option<AcceleratorInfo> {
    let mut fields: Vec<&str> = line.split(',').map(|field| field.trim()).collect();
    if fields.len() < 5 {
        return None;
    }
    let index: usize = fields.first()?.parse().ok()?;
    let uuid = (*fields.get(1)?).to_string();
    // The two numbers are the last fields of the answer.
    let memory_used_mb = fields.pop()?.parse().ok()?;
    let memory_total_mb = fields.pop()?.parse().ok()?;
    let name = fields[2..].join(", ");
    let name = if name.is_empty() {
        "NVIDIA GPU".to_string()
    } else {
        name
    };
    Some(AcceleratorInfo {
        kind: Accelerator::Nvidia,
        index,
        name,
        uuid,
        memory_total_mb,
        memory_used_mb,
    })
}

/// Parse the information the kernel module reports about one card.
///
/// ```text
/// Model:         Quadro M4000M
/// IRQ:           127
/// GPU UUID:      GPU-48068102-85fe-8e17-61fe-74e9a7f490eb
/// Device Minor:  0
/// ```
fn parse_kernel_gpu(text: &str) -> Option<AcceleratorInfo> {
    let mut name = None;
    let mut uuid = None;
    let mut minor = None;
    for line in text.lines() {
        let Some((key, value)) = line.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match key.trim() {
            "Model" => name = Some(value.to_string()),
            "GPU UUID" => uuid = Some(value.to_string()),
            "Device Minor" => minor = value.parse().ok(),
            _ => {}
        }
    }
    Some(AcceleratorInfo {
        kind: Accelerator::Nvidia,
        index: minor?,
        name: name?,
        uuid: uuid.unwrap_or_default(),
        // The kernel reports no memory of the card.
        memory_total_mb: 0,
        memory_used_mb: 0,
    })
}

/// Query the NVIDIA driver for the processes holding a device.
fn detect_nvidia_processes() -> Vec<AcceleratorProcess> {
    let output = Command::new("nvidia-smi")
        .args([
            "--query-compute-apps=pid,process_name,used_memory,gpu_uuid",
            "--format=csv,noheader,nounits",
        ])
        .output();
    let Ok(output) = output else {
        return Vec::new();
    };
    if !output.status.success() {
        return Vec::new();
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .filter_map(parse_nvidia_process)
        .collect()
}

/// Parse one line of the answer about the processes.
fn parse_nvidia_process(line: &str) -> Option<AcceleratorProcess> {
    let mut fields: Vec<&str> = line.split(',').map(|field| field.trim()).collect();
    if fields.len() < 3 {
        return None;
    }
    let pid: u32 = fields.first()?.parse().ok()?;
    // The identifier of the device and the memory are the last fields.
    let gpu_uuid = fields
        .pop()
        .filter(|uuid| !uuid.is_empty())
        .map(str::to_string);
    let used_memory_mb = fields.pop()?.parse().ok()?;
    let name = fields[1..].join(", ");
    let name = if name.is_empty() {
        "unknown".to_string()
    } else {
        name
    };
    Some(AcceleratorProcess {
        pid,
        name,
        used_memory_mb,
        gpu_uuid,
    })
}

/// Detect Intel integrated GPUs through the DRM render nodes.
fn detect_intel() -> Vec<AcceleratorInfo> {
    let Ok(entries) = std::fs::read_dir("/dev/dri") else {
        return Vec::new();
    };
    let mut indices: Vec<usize> = entries
        .filter_map(|entry| {
            let name = entry.ok()?.file_name().to_string_lossy().to_string();
            let index = name.strip_prefix("renderD")?.parse::<usize>().ok()?;
            Some(index)
        })
        .collect();
    indices.sort_unstable();
    indices
        .into_iter()
        .enumerate()
        .map(|(index, _)| AcceleratorInfo {
            kind: Accelerator::Intel,
            index,
            name: "Intel integrated GPU".to_string(),
            uuid: String::new(),
            memory_total_mb: 0,
            memory_used_mb: 0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An inventory with `nvidia` NVIDIA devices and `intel` Intel devices.
    fn inventory(nvidia: usize, intel: usize) -> AcceleratorInventory {
        AcceleratorInventory {
            nvidia: (0..nvidia)
                .map(|index| AcceleratorInfo {
                    kind: Accelerator::Nvidia,
                    index,
                    name: "Quadro M4000M".to_string(),
                    uuid: format!("GPU-{index}"),
                    memory_total_mb: 4096,
                    memory_used_mb: 0,
                })
                .collect(),
            intel: (0..intel)
                .map(|index| AcceleratorInfo {
                    kind: Accelerator::Intel,
                    index,
                    name: "Intel HD 530".to_string(),
                    uuid: String::new(),
                    memory_total_mb: 0,
                    memory_used_mb: 0,
                })
                .collect(),
            busy_processes: Vec::new(),
            memory_measured: true,
        }
    }

    #[test]
    fn nvidia_is_preferred_over_intel_and_cpu() {
        let prefs = vec![
            GpuPreference::Nvidia,
            GpuPreference::Intel,
            GpuPreference::Cpu,
        ];
        assert_eq!(inventory(1, 1).select_backend(&prefs), Backend::Cuda);
    }

    #[test]
    fn intel_is_used_when_no_nvidia_device_is_present() {
        let prefs = vec![
            GpuPreference::Nvidia,
            GpuPreference::Intel,
            GpuPreference::Cpu,
        ];
        assert_eq!(inventory(0, 1).select_backend(&prefs), Backend::Vulkan);
    }

    #[test]
    fn cpu_is_the_last_resort() {
        let prefs = vec![
            GpuPreference::Nvidia,
            GpuPreference::Intel,
            GpuPreference::Cpu,
        ];
        assert_eq!(inventory(0, 0).select_backend(&prefs), Backend::Cpu);
    }

    #[test]
    fn an_empty_preference_list_falls_back_to_the_cpu() {
        assert_eq!(inventory(1, 1).select_backend(&[]), Backend::Cpu);
    }

    #[test]
    fn the_cuda_backend_only_exposes_the_first_device() {
        assert_eq!(Backend::Cuda.visible_devices(), Some("0"));
        assert_eq!(Backend::Vulkan.visible_devices(), None);
        assert_eq!(Backend::Cpu.visible_devices(), None);
    }

    #[test]
    fn the_cpu_backend_keeps_every_layer_on_the_cpu() {
        assert_eq!(Backend::Cpu.gpu_layers(), 0);
        assert_eq!(Backend::Cuda.gpu_layers(), 99);
    }

    #[test]
    fn a_busy_accelerator_is_reported() {
        let mut inv = inventory(1, 0);
        assert!(!inv.is_busy());
        inv.busy_processes.push(AcceleratorProcess {
            pid: 42,
            name: "llama-server".to_string(),
            used_memory_mb: 3000,
            gpu_uuid: Some("GPU-0".to_string()),
        });
        assert!(inv.is_busy());
        assert!(inv.busy_summary().contains("pid 42"));
    }

    #[test]
    fn the_primary_nvidia_device_is_the_first_one() {
        let inv = inventory(2, 0);
        assert_eq!(inv.primary_nvidia().unwrap().index, 0);
        assert_eq!(inv.all().len(), 2);
    }

    #[test]
    fn the_free_memory_of_a_device_is_the_total_minus_the_used() {
        let mut device = inventory(1, 0).nvidia.remove(0);
        device.memory_used_mb = 1200;
        assert_eq!(device.free_memory_mb(), 2896);
    }

    #[test]
    fn a_full_device_has_no_free_memory() {
        let mut device = inventory(1, 0).nvidia.remove(0);
        device.memory_used_mb = 5000;
        assert_eq!(device.free_memory_mb(), 0);
    }

    #[test]
    fn a_device_line_with_a_commas_in_its_name_is_parsed() {
        // A device name may hold a comma; the two numbers and the index are
        // taken from the ends of the line, so the name survives.
        let parsed = parse_nvidia_device("1, GPU-abc, Quadro M4000M, 4 GB, 4096, 1200").unwrap();
        assert_eq!(parsed.index, 1);
        assert_eq!(parsed.uuid, "GPU-abc");
        assert_eq!(parsed.name, "Quadro M4000M, 4 GB");
        assert_eq!(parsed.memory_total_mb, 4096);
        assert_eq!(parsed.memory_used_mb, 1200);
    }

    #[test]
    fn a_device_line_that_is_not_an_answer_is_ignored() {
        assert!(parse_nvidia_device("").is_none());
        assert!(parse_nvidia_device("no card, no memory").is_none());
    }

    #[test]
    fn the_kernel_reports_the_cards_of_the_module() {
        let text = "Model: \t\t Quadro M4000M\nIRQ: \t\t 127\nGPU UUID: \t GPU-48068102\nDevice Minor: \t 0\n";
        let parsed = parse_kernel_gpu(text).expect("the card should be read");
        assert_eq!(parsed.kind, Accelerator::Nvidia);
        assert_eq!(parsed.index, 0);
        assert_eq!(parsed.name, "Quadro M4000M");
        assert_eq!(parsed.uuid, "GPU-48068102");
        // The kernel reports no memory of the card.
        assert_eq!(parsed.memory_total_mb, 0);
        assert_eq!(parsed.free_memory_mb(), 0);
    }

    #[test]
    fn a_card_the_kernel_does_not_describe_is_ignored() {
        assert!(parse_kernel_gpu("Model: Quadro M4000M\n").is_none());
        assert!(parse_kernel_gpu("").is_none());
    }

    #[test]
    fn a_process_line_carries_the_device_it_holds() {
        let parsed =
            parse_nvidia_process("4242, /usr/bin/llama-server, 3036, GPU-48068102").unwrap();
        assert_eq!(parsed.pid, 4242);
        assert_eq!(parsed.name, "/usr/bin/llama-server");
        assert_eq!(parsed.used_memory_mb, 3036);
        assert_eq!(parsed.gpu_uuid.as_deref(), Some("GPU-48068102"));
    }

    #[test]
    fn a_process_without_a_device_is_attributed_to_the_card() {
        let inv = inventory(1, 0);
        let process = AcceleratorProcess {
            pid: 1,
            name: "game".to_string(),
            used_memory_mb: 900,
            gpu_uuid: None,
        };
        assert!(process.holds(&inv.nvidia[0]));
    }

    #[test]
    fn a_process_is_attributed_to_the_device_it_runs_on() {
        let inv = inventory(2, 0);
        let first = AcceleratorProcess {
            pid: 1,
            name: "game".to_string(),
            used_memory_mb: 900,
            gpu_uuid: Some("GPU-1".to_string()),
        };
        let second = AcceleratorProcess {
            pid: 2,
            name: "llama-server".to_string(),
            used_memory_mb: 3000,
            gpu_uuid: Some("GPU-0".to_string()),
        };
        let mut inv = inv;
        inv.busy_processes = vec![first, second];
        assert_eq!(inv.held_memory_mb(&inv.nvidia[0], |_| true), 3000);
        assert_eq!(inv.held_memory_mb(&inv.nvidia[1], |_| true), 900);
        assert_eq!(inv.holders(&inv.nvidia[0], |_| true).len(), 1);
        assert_eq!(inv.holders(&inv.nvidia[1], |_| true).len(), 1);
    }
}
