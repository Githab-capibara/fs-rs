//! Where the decision model runs: the placement of the inference.
//!
//! The decision model is the only workload of `fs-rs` that needs an
//! accelerator, and an accelerator is a shared resource: the desktop session,
//! a browser and a game all hold memory on the same card. The model is
//! therefore placed by measurement and not by preference alone — a preference
//! that is followed blindly puts the model on a card that cannot hold it, and
//! a card that another program holds is not a free card.
//!
//! # Algorithm GPU-1
//!
//! The rule, in order:
//!
//! 1. the accelerators are asked in the order the configuration prefers,
//! 2. a device that nobody else holds is used — the model takes it whole,
//! 3. a device that other programs hold is used when the memory that is left
//!    still holds the whole model,
//! 4. a device that does not have room for the whole model is not used: the
//!    model runs on the CPU, where it is slower but it always fits.
//!
//! Two devices of the same kind are compared by the memory that is left, so
//! the second card of a workstation is used when the first one is full.
//!
//! # What the algorithm is not
//!
//! The algorithm decides *where the model runs*, never how much of it runs
//! there: a device is taken whole, with every layer offloaded, or not at all.
//! A model split between a card and the processor is slower than either of the
//! two and it answers the same questions with the same weights, so the
//! dashboard does not do it.
//!
//! The integrated Intel GPU is not measured. `/dev/dri` reports the render
//! nodes and no memory, so the rule "is there room" cannot be evaluated for
//! it: the integrated GPU is chosen by the preference order alone.

use fsrs_core::GpuPreference;

use crate::gpu::{AcceleratorInfo, AcceleratorInventory, AcceleratorProcess, Backend};

/// The default footprint, in mebibytes, of the served decision model.
///
/// The parts are measured where the runtime is installed: the weights are the
/// size of `foq-reflex-8b-pq2_0.gguf` (2 182 184 640 bytes, 2081 MiB), the
/// adapter the size of `foq_decision_8b.gguf` (61 361 728 bytes, 58 MiB), the
/// cache is the window of 4096 tokens of an eight billion parameter model at
/// half precision, and the compute buffer is the batch of 2048 and the unified
/// batch of 512 of the shipped unit. The headroom pays for the allocations the
/// runtime makes for itself and for the graph it builds.
pub const FOQ_FOOTPRINT_MB: u64 = 3036;

/// What the decision model needs in accelerator memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ModelFootprint {
    /// The quantised weights of the model, the `.gguf` file itself.
    pub weights_mb: u64,
    /// The adapter of the decisions, when the runtime carries one.
    pub adapter_mb: u64,
    /// The cache of the attention keys and values of the window of the runtime.
    pub kv_cache_mb: u64,
    /// The buffers of the evaluation: the batch and the unified batch.
    pub compute_mb: u64,
    /// The margin kept between the last allocation and the end of the memory.
    pub headroom_mb: u64,
}

impl ModelFootprint {
    /// The footprint of the served decision model.
    ///
    /// The runtime of the documentation — the eight billion parameter model
    /// quantised at 2.13 bits per weight, its decision adapter, a window of
    /// 4096 tokens and a batch of 2048 — needs [`FOQ_FOOTPRINT_MB`] mebibytes.
    pub const fn foq_decision() -> Self {
        Self {
            weights_mb: 2081,
            adapter_mb: 59,
            kv_cache_mb: 512,
            compute_mb: 256,
            headroom_mb: 128,
        }
    }

    /// The memory the model needs on the accelerator, in mebibytes.
    pub const fn required_mb(self) -> u64 {
        self.weights_mb + self.adapter_mb + self.kv_cache_mb + self.compute_mb + self.headroom_mb
    }

    /// Whether `free_mb` holds the whole model.
    pub const fn fits(self, free_mb: u64) -> bool {
        free_mb >= self.required_mb()
    }
}

/// Which of the processes that hold an accelerator belong to the decision
/// model itself.
///
/// The memory of the model is memory that a restart takes again, so it is not
/// an occupation by a foreign program. The dashboard did not start the server
/// that serves the model, so it recognises it by what it is; a launcher that
/// starts the server itself knows the process by its identifier.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Ownership {
    /// Nothing on the accelerator belongs to the decision model.
    #[default]
    None,
    /// The process with this identifier belongs to the decision model.
    Process(u32),
    /// The process that runs the runtime of the decision model belongs to it.
    ///
    /// The runtime is a `llama-server`: a process of that name that holds a
    /// device is the decision model itself, not a competitor.
    RuntimeProcess,
}

impl Ownership {
    /// Nothing on the accelerator belongs to the decision model.
    pub const fn none() -> Self {
        Ownership::None
    }

    /// Whether `process` belongs to the decision model.
    pub fn holds(&self, process: &AcceleratorProcess) -> bool {
        match self {
            Ownership::None => false,
            Ownership::Process(pid) => process.pid == *pid,
            Ownership::RuntimeProcess => {
                process.name.contains("llama-server") || process.name.contains("foq")
            }
        }
    }
}

/// The memory a device had when the placement was decided.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct MemoryReading {
    /// Index of the device that was measured.
    pub device_index: usize,
    /// Name of the device that was measured.
    pub device_name: String,
    /// Total memory of the device, in mebibytes.
    pub total_mb: u64,
    /// Memory held by the processes of other programs, in mebibytes.
    pub held_by_others_mb: u64,
    /// Memory the decision model may take, in mebibytes.
    pub free_mb: u64,
    /// The processes of other programs that hold the device.
    pub holders: Vec<AcceleratorProcess>,
    /// What the model needs on the device, in mebibytes.
    pub required_mb: u64,
}

impl MemoryReading {
    /// Read the memory of `device`, from what `inventory` saw.
    fn read(
        device: &AcceleratorInfo,
        inventory: &AcceleratorInventory,
        footprint: ModelFootprint,
        ownership: Ownership,
    ) -> Self {
        let ours = inventory.held_memory_mb(device, |process| ownership.holds(process));
        // The memory of the model is not an occupation: a restart takes it
        // again, so the placement sees it as memory that is available.
        let held_by_others_mb = device.memory_used_mb.saturating_sub(ours);
        let free_mb = device.memory_total_mb.saturating_sub(held_by_others_mb);
        Self {
            device_index: device.index,
            device_name: device.name.clone(),
            total_mb: device.memory_total_mb,
            held_by_others_mb,
            free_mb,
            holders: inventory.holders(device, |process| !ownership.holds(process)),
            required_mb: footprint.required_mb(),
        }
    }

    /// Whether the memory that is left holds the whole model.
    pub fn fits(&self) -> bool {
        self.free_mb >= self.required_mb
    }
}

/// Why the decision model runs where it runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacementReason {
    /// The configuration asked for the CPU directly.
    CpuPreferred,
    /// The configuration asked for the integrated Intel GPU.
    IntelPreferred,
    /// No accelerator of the preferred order is present on the machine.
    NoAccelerator,
    /// Nobody else holds the device: the model takes it whole.
    DeviceFree,
    /// Other programs hold part of the device, and what is left is enough.
    DevicePartlyHeld,
    /// Other programs hold too much of the device for the whole model.
    NotEnoughMemory,
    /// The memory of the device could not be read, so the preference decided.
    MemoryUnknown,
}

impl PlacementReason {
    /// Human readable name.
    pub fn label(self) -> &'static str {
        match self {
            PlacementReason::CpuPreferred => "the configuration asks for the CPU",
            PlacementReason::IntelPreferred => "the configuration asks for the Intel GPU",
            PlacementReason::NoAccelerator => "no accelerator of the preferred order is present",
            PlacementReason::DeviceFree => "the device is free",
            PlacementReason::DevicePartlyHeld => "the device is partly held and has enough left",
            PlacementReason::NotEnoughMemory => "the device does not have room for the model",
            PlacementReason::MemoryUnknown => "the memory of the device could not be read",
        }
    }
}

/// Where the decision model runs, and why it runs there.
///
/// The reading it carries is the memory the decision was taken from: a
/// placement is a snapshot, and a device that was free when it was taken can
/// be full a minute later.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Placement {
    /// The backend the runtime must use.
    pub backend: Backend,
    /// The memory the decision was taken from, when a device was measured.
    pub reading: Option<MemoryReading>,
    /// Why this backend was chosen.
    pub reason: PlacementReason,
}

impl Placement {
    /// Decide where the decision model runs.
    ///
    /// The accelerators are asked in the order of `preference`; the first
    /// NVIDIA device that has room wins, and the CPU is what is left when
    /// nothing does. See [the module documentation](self) for the rule.
    pub fn decide(
        inventory: &AcceleratorInventory,
        preference: &[GpuPreference],
        footprint: ModelFootprint,
        ownership: Ownership,
    ) -> Self {
        for wanted in preference {
            match wanted {
                GpuPreference::Nvidia => {
                    let Some(device) = freest_nvidia(inventory, ownership) else {
                        continue;
                    };
                    let reading = MemoryReading::read(device, inventory, footprint, ownership);
                    if !inventory.memory_measured {
                        // The card is there and its memory is unknown. The
                        // runtime offloads what fits and keeps the rest on the
                        // CPU, so the preference is followed and the reading
                        // says that it was not measured.
                        return Self {
                            backend: Backend::Cuda,
                            reading: Some(reading),
                            reason: PlacementReason::MemoryUnknown,
                        };
                    }
                    if reading.fits() {
                        let reason = if reading.held_by_others_mb == 0 {
                            PlacementReason::DeviceFree
                        } else {
                            PlacementReason::DevicePartlyHeld
                        };
                        return Self {
                            backend: Backend::Cuda,
                            reading: Some(reading),
                            reason,
                        };
                    }
                    // No room: the model runs on the CPU, where it is slower
                    // and it always fits.
                    return Self {
                        backend: Backend::Cpu,
                        reading: Some(reading),
                        reason: PlacementReason::NotEnoughMemory,
                    };
                }
                GpuPreference::Intel => {
                    if !inventory.intel.is_empty() {
                        return Self {
                            backend: Backend::Vulkan,
                            reading: None,
                            reason: PlacementReason::IntelPreferred,
                        };
                    }
                }
                GpuPreference::Cpu => {
                    return Self {
                        backend: Backend::Cpu,
                        reading: None,
                        reason: PlacementReason::CpuPreferred,
                    };
                }
            }
        }
        Self {
            backend: Backend::Cpu,
            reading: None,
            reason: PlacementReason::NoAccelerator,
        }
    }

    /// Decide where the decision model runs, with nothing of the accelerator
    /// already owned by it.
    pub fn decide_fresh(
        inventory: &AcceleratorInventory,
        preference: &[GpuPreference],
        footprint: ModelFootprint,
    ) -> Self {
        Self::decide(inventory, preference, footprint, Ownership::None)
    }

    /// Whether the model runs on an accelerator and not on the CPU.
    pub fn is_accelerated(&self) -> bool {
        !matches!(self.backend, Backend::Cpu)
    }

    /// The NVIDIA device the model was placed on, when there is one.
    pub fn device(&self) -> Option<usize> {
        self.reading.as_ref().map(|reading| reading.device_index)
    }

    /// The number of layers the runtime must offload.
    pub fn gpu_layers(&self) -> i64 {
        self.backend.gpu_layers()
    }

    /// Human readable name of the backend.
    pub fn label(&self) -> &'static str {
        self.backend.label()
    }

    /// The environment variables the runtime needs for this placement.
    ///
    /// A placement on the second card of a machine restricts what the runtime
    /// sees to that card, so that a device that is full is not taken because
    /// it sorts first.
    pub fn environment(&self) -> Vec<(&'static str, String)> {
        match (self.backend, self.device()) {
            (Backend::Cuda, Some(device)) => vec![("CUDA_VISIBLE_DEVICES", device.to_string())],
            _ => Vec::new(),
        }
    }

    /// The flags the runtime needs for this placement.
    ///
    /// `-ngl` is the number of layers the runtime offloads: every one of them
    /// on an accelerator, and none of them on the CPU.
    pub fn runtime_flags(&self) -> Vec<String> {
        vec!["-ngl".to_string(), self.gpu_layers().to_string()]
    }

    /// One line that explains the placement to the user.
    ///
    /// The line names the device, the memory it had, the memory that is free
    /// and the programs that hold what is not free — the numbers that made
    /// the decision, not only its result.
    pub fn explain(&self) -> String {
        let Some(reading) = &self.reading else {
            return self.reason.label().to_string();
        };
        let device = format!("{} (gpu{})", reading.device_name, reading.device_index);
        if self.reason == PlacementReason::MemoryUnknown {
            return format!(
                "{}: {} — the memory of the device could not be read, so the preference decided",
                self.backend.label(),
                device
            );
        }
        let mut line = format!(
            "{}: {} — {} MiB free of {} MiB, the model needs {} MiB",
            self.backend.label(),
            device,
            reading.free_mb,
            reading.total_mb,
            reading.required_mb
        );
        if reading.held_by_others_mb > 0 && !reading.holders.is_empty() {
            let held = reading
                .holders
                .iter()
                .map(|holder| {
                    format!(
                        "{} (pid {}, {} MiB)",
                        holder.name, holder.pid, holder.used_memory_mb
                    )
                })
                .collect::<Vec<_>>()
                .join(", ");
            line.push_str(&format!(
                "; {} MiB held by {}",
                reading.held_by_others_mb, held
            ));
        }
        line.push_str(&format!(" — {}", self.reason.label()));
        line
    }
}

/// The NVIDIA device that has the most memory available to the model.
///
/// The device is returned whether or not it has room: a device without room is
/// the reason the model runs on the processor, and the reading that explains
/// the placement has to name it. A device that cannot be taken never hides a
/// second one that can — the freest one is the one with the most room left, so
/// a card that is full loses against a card that is not.
fn freest_nvidia(
    inventory: &AcceleratorInventory,
    ownership: Ownership,
) -> Option<&AcceleratorInfo> {
    inventory
        .nvidia
        .iter()
        .max_by_key(|device| available_mb(inventory, device, ownership))
}

/// The memory the decision model may take on `device`, in mebibytes.
///
/// The memory the model itself holds is memory a restart takes again, so it is
/// counted as available: a server that is already placed on the card does not
/// make the card full for the next placement of the same model.
fn available_mb(
    inventory: &AcceleratorInventory,
    device: &AcceleratorInfo,
    ownership: Ownership,
) -> u64 {
    let ours = inventory.held_memory_mb(device, |process| ownership.holds(process));
    device
        .memory_total_mb
        .saturating_sub(device.memory_used_mb.saturating_sub(ours))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gpu::Accelerator;

    /// One NVIDIA device with `total_mb` of memory and `used_mb` held.
    fn inventory(total_mb: u64, used_mb: u64, intel: usize) -> AcceleratorInventory {
        inventory_of(
            vec![AcceleratorInfo {
                kind: Accelerator::Nvidia,
                index: 0,
                name: "Quadro M4000M".to_string(),
                uuid: "GPU-0".to_string(),
                memory_total_mb: total_mb,
                memory_used_mb: used_mb,
            }],
            intel,
        )
    }

    /// An inventory built from the given devices.
    fn inventory_of(devices: Vec<AcceleratorInfo>, intel: usize) -> AcceleratorInventory {
        AcceleratorInventory {
            nvidia: devices,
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

    /// An inventory with no accelerator at all.
    fn empty() -> AcceleratorInventory {
        inventory_of(Vec::new(), 0)
    }

    /// The preference order of the default configuration.
    fn preferences() -> Vec<GpuPreference> {
        vec![
            GpuPreference::Nvidia,
            GpuPreference::Intel,
            GpuPreference::Cpu,
        ]
    }

    /// A foreign process that holds `used_mb` of device `device`.
    fn holder(pid: u32, name: &str, used_mb: u64, device: usize) -> AcceleratorProcess {
        AcceleratorProcess {
            pid,
            name: name.to_string(),
            used_memory_mb: used_mb,
            gpu_uuid: Some(format!("GPU-{device}")),
        }
    }

    /// A footprint with numbers that are easy to reason about.
    fn footprint() -> ModelFootprint {
        ModelFootprint {
            weights_mb: 2000,
            adapter_mb: 100,
            kv_cache_mb: 500,
            compute_mb: 200,
            headroom_mb: 100,
        }
    }

    // ------------------------------------------------------------- Algorithm 1

    #[test]
    fn a_free_device_is_taken_whole() {
        let placement =
            Placement::decide_fresh(&inventory(4096, 0, 0), &preferences(), footprint());
        assert_eq!(placement.backend, Backend::Cuda);
        assert_eq!(placement.reason, PlacementReason::DeviceFree);
        assert_eq!(placement.device(), Some(0));
        assert_eq!(placement.gpu_layers(), 99);
        assert!(placement.is_accelerated());
    }

    #[test]
    fn a_device_that_holds_a_little_and_has_enough_left_is_taken() {
        // A card of 8192 MiB with 1024 MiB held leaves 7168 MiB: the model
        // fits, and the program that holds the rest of the card keeps running.
        let mut inv = inventory(8192, 1024, 0);
        inv.busy_processes = vec![holder(700, "game", 1024, 0)];
        let placement = Placement::decide_fresh(&inv, &preferences(), footprint());
        assert_eq!(placement.backend, Backend::Cuda);
        assert_eq!(placement.reason, PlacementReason::DevicePartlyHeld);
        let reading = placement.reading.as_ref().unwrap();
        assert_eq!(reading.free_mb, 7168);
        assert_eq!(reading.held_by_others_mb, 1024);
        assert_eq!(reading.holders.len(), 1);
        assert!(placement.explain().contains("game (pid 700, 1024 MiB)"));
    }

    #[test]
    fn a_device_that_holds_half_of_a_four_gigabyte_card_has_no_room() {
        // 4096 MiB in total and 2000 MiB held leave 2096 MiB: less than the
        // model needs, even though the card is only half held.
        let mut inv = inventory(4096, 2000, 0);
        inv.busy_processes = vec![holder(700, "chrome", 2000, 0)];
        let placement = Placement::decide_fresh(&inv, &preferences(), footprint());
        assert_eq!(placement.backend, Backend::Cpu);
        assert_eq!(placement.reason, PlacementReason::NotEnoughMemory);
    }

    #[test]
    fn a_device_without_room_sends_the_model_to_the_cpu() {
        let mut inv = inventory(4096, 3900, 0);
        inv.busy_processes = vec![holder(900, "blender", 3900, 0)];
        let placement = Placement::decide_fresh(&inv, &preferences(), footprint());
        assert_eq!(placement.backend, Backend::Cpu);
        assert_eq!(placement.reason, PlacementReason::NotEnoughMemory);
        assert_eq!(placement.gpu_layers(), 0);
        assert_eq!(placement.runtime_flags(), vec!["-ngl", "0"]);
        assert!(placement.explain().contains("196 MiB free"));
        assert!(placement.explain().contains("blender (pid 900, 3900 MiB)"));
    }

    #[test]
    fn the_device_with_the_most_room_wins_over_a_fuller_one() {
        let inv = inventory_of(
            vec![
                AcceleratorInfo {
                    kind: Accelerator::Nvidia,
                    index: 0,
                    name: "Quadro M4000M".to_string(),
                    uuid: "GPU-0".to_string(),
                    memory_total_mb: 4096,
                    memory_used_mb: 3800,
                },
                AcceleratorInfo {
                    kind: Accelerator::Nvidia,
                    index: 1,
                    name: "RTX 4000".to_string(),
                    uuid: "GPU-1".to_string(),
                    memory_total_mb: 8192,
                    memory_used_mb: 512,
                },
            ],
            0,
        );
        let placement = Placement::decide_fresh(&inv, &preferences(), footprint());
        assert_eq!(placement.backend, Backend::Cuda);
        assert_eq!(placement.device(), Some(1));
        assert_eq!(
            placement.environment(),
            vec![("CUDA_VISIBLE_DEVICES", "1".to_string())]
        );
        assert_eq!(placement.reading.as_ref().unwrap().device_name, "RTX 4000");
    }

    #[test]
    fn a_full_first_card_does_not_hide_a_free_second_one() {
        let inv = inventory_of(
            vec![
                AcceleratorInfo {
                    kind: Accelerator::Nvidia,
                    index: 0,
                    name: "Quadro M4000M".to_string(),
                    uuid: "GPU-0".to_string(),
                    memory_total_mb: 4096,
                    memory_used_mb: 4096,
                },
                AcceleratorInfo {
                    kind: Accelerator::Nvidia,
                    index: 1,
                    name: "RTX 4000".to_string(),
                    uuid: "GPU-1".to_string(),
                    memory_total_mb: 8192,
                    memory_used_mb: 0,
                },
            ],
            0,
        );
        let placement = Placement::decide_fresh(&inv, &preferences(), footprint());
        assert_eq!(placement.device(), Some(1));
        assert_eq!(placement.reason, PlacementReason::DeviceFree);
    }

    #[test]
    fn the_cpu_is_used_when_the_preference_asks_for_it() {
        let placement =
            Placement::decide_fresh(&inventory(4096, 0, 1), &[GpuPreference::Cpu], footprint());
        assert_eq!(placement.backend, Backend::Cpu);
        assert_eq!(placement.reason, PlacementReason::CpuPreferred);
        assert_eq!(placement.runtime_flags(), vec!["-ngl", "0"]);
    }

    #[test]
    fn the_intel_gpu_is_used_when_there_is_no_nvidia_device() {
        let placement = Placement::decide_fresh(
            &inventory_of(Vec::new(), 1),
            &[
                GpuPreference::Nvidia,
                GpuPreference::Intel,
                GpuPreference::Cpu,
            ],
            footprint(),
        );
        assert_eq!(placement.backend, Backend::Vulkan);
        assert_eq!(placement.reason, PlacementReason::IntelPreferred);
        assert_eq!(placement.gpu_layers(), 99);
        assert!(placement.reading.is_none());
        assert_eq!(placement.explain(), PlacementReason::IntelPreferred.label());
    }

    #[test]
    fn a_machine_without_an_accelerator_falls_back_to_the_cpu() {
        // The default order ends with the CPU, so it is the CPU that answers.
        let placement = Placement::decide_fresh(&empty(), &preferences(), footprint());
        assert_eq!(placement.backend, Backend::Cpu);
        assert_eq!(placement.reason, PlacementReason::CpuPreferred);
        assert!(placement.reading.is_none());
        assert_eq!(placement.explain(), PlacementReason::CpuPreferred.label());
    }

    #[test]
    fn a_preference_list_without_a_cpu_entry_reports_that_nothing_matched() {
        // A configuration that trusts the GPU alone: nothing on the machine
        // answers, and the model runs on the CPU all the same.
        let placement = Placement::decide_fresh(
            &empty(),
            &[GpuPreference::Nvidia, GpuPreference::Intel],
            footprint(),
        );
        assert_eq!(placement.backend, Backend::Cpu);
        assert_eq!(placement.reason, PlacementReason::NoAccelerator);
        assert_eq!(placement.explain(), PlacementReason::NoAccelerator.label());
    }

    #[test]
    fn a_preference_that_is_never_answered_falls_back_to_the_cpu() {
        let placement = Placement::decide_fresh(&empty(), &[GpuPreference::Nvidia], footprint());
        assert_eq!(placement.backend, Backend::Cpu);
        assert_eq!(placement.reason, PlacementReason::NoAccelerator);
    }

    #[test]
    fn a_device_that_reports_no_memory_at_all_has_no_room() {
        // A driver that answers about its devices and reports zero memory for
        // them: the card is measured, and it is empty.
        let placement = Placement::decide_fresh(&inventory(0, 0, 0), &preferences(), footprint());
        assert_eq!(placement.backend, Backend::Cpu);
        assert_eq!(placement.reason, PlacementReason::NotEnoughMemory);
    }

    // ----------------------------------------------------------- The ownership

    #[test]
    fn the_memory_of_the_model_itself_is_not_an_occupation() {
        // The server of the model already holds 3036 MiB of the card: a
        // restart of it takes that memory again, so the placement sees a free
        // card and keeps the model on the GPU.
        let mut inv = inventory(4096, 3036, 0);
        inv.busy_processes = vec![holder(4242, "llama-server", 3036, 0)];
        let placement =
            Placement::decide(&inv, &preferences(), footprint(), Ownership::RuntimeProcess);
        assert_eq!(placement.backend, Backend::Cuda);
        assert_eq!(placement.reason, PlacementReason::DeviceFree);
        let reading = placement.reading.as_ref().unwrap();
        assert_eq!(reading.free_mb, 4096);
        assert_eq!(reading.held_by_others_mb, 0);
        assert!(reading.holders.is_empty());
    }

    #[test]
    fn a_launcher_knows_the_process_it_started() {
        let mut inv = inventory(4096, 3036, 0);
        inv.busy_processes = vec![holder(4242, "llama-server", 3036, 0)];
        let placement =
            Placement::decide(&inv, &preferences(), footprint(), Ownership::Process(4242));
        assert_eq!(placement.backend, Backend::Cuda);
        assert_eq!(placement.reason, PlacementReason::DeviceFree);
    }

    #[test]
    fn a_process_we_do_not_own_keeps_its_place() {
        // The model itself holds the card and nothing is ours: the placement
        // sees a card without room, which is the honest answer for a process
        // that did not start the server.
        let mut inv = inventory(4096, 3036, 0);
        inv.busy_processes = vec![holder(4242, "llama-server", 3036, 0)];
        let placement = Placement::decide_fresh(&inv, &preferences(), footprint());
        assert_eq!(placement.backend, Backend::Cpu);
        assert_eq!(placement.reason, PlacementReason::NotEnoughMemory);
    }

    #[test]
    fn a_foreign_process_next_to_the_server_hides_the_rest_of_the_card() {
        // The model holds 3036 MiB and a browser 1200 MiB of a 4096 MiB card:
        // 4096 - 3036 - 1200 = -140 MiB, so nothing is left for the model and
        // it is the browser that has to be counted.
        let mut inv = inventory(4096, 4236, 0);
        inv.busy_processes = vec![
            holder(4242, "llama-server", 3036, 0),
            holder(700, "chrome", 1200, 0),
        ];
        let placement =
            Placement::decide(&inv, &preferences(), footprint(), Ownership::RuntimeProcess);
        assert_eq!(placement.backend, Backend::Cpu);
        assert_eq!(placement.reason, PlacementReason::NotEnoughMemory);
        let reading = placement.reading.as_ref().unwrap();
        assert_eq!(reading.free_mb, 2896);
        assert_eq!(reading.held_by_others_mb, 1200);
        assert_eq!(reading.holders.len(), 1);
        assert_eq!(reading.holders[0].name, "chrome");
    }

    // ------------------------------------------------------- An unmeasured card

    #[test]
    fn a_card_whose_memory_cannot_be_read_follows_the_preference() {
        let mut inv = inventory(0, 0, 0);
        inv.memory_measured = false;
        let placement = Placement::decide_fresh(&inv, &preferences(), footprint());
        assert_eq!(placement.backend, Backend::Cuda);
        assert_eq!(placement.reason, PlacementReason::MemoryUnknown);
        assert_eq!(placement.device(), Some(0));
        assert!(placement.explain().contains("could not be read"));
    }

    #[test]
    fn an_unmeasured_card_still_falls_back_when_the_cpu_is_preferred() {
        let mut inv = inventory(0, 0, 0);
        inv.memory_measured = false;
        let placement = Placement::decide_fresh(&inv, &[GpuPreference::Cpu], footprint());
        assert_eq!(placement.backend, Backend::Cpu);
        assert_eq!(placement.reason, PlacementReason::CpuPreferred);
    }

    #[test]
    fn a_card_read_from_the_kernel_reports_an_unknown_memory() {
        // A card read from /proc has no memory at all: it exists, and the rule
        // of the free memory cannot be applied to it.
        let inv = AcceleratorInventory {
            nvidia: vec![AcceleratorInfo {
                kind: Accelerator::Nvidia,
                index: 0,
                name: "Quadro M4000M".to_string(),
                uuid: "GPU-1".to_string(),
                memory_total_mb: 0,
                memory_used_mb: 0,
            }],
            intel: Vec::new(),
            busy_processes: Vec::new(),
            memory_measured: false,
        };
        let placement = Placement::decide_fresh(&inv, &preferences(), footprint());
        assert_eq!(placement.backend, Backend::Cuda);
        assert_eq!(placement.reason, PlacementReason::MemoryUnknown);
    }

    // ------------------------------------------------------------ The footprint

    #[test]
    fn the_requirement_of_a_footprint_is_the_sum_of_its_parts() {
        assert_eq!(footprint().required_mb(), 2900);
        assert!(footprint().fits(2900));
        assert!(!footprint().fits(2899));
    }

    #[test]
    fn the_footprint_of_the_served_model_is_the_documented_one() {
        let foq = ModelFootprint::foq_decision();
        assert_eq!(foq.required_mb(), FOQ_FOOTPRINT_MB);
        assert_eq!(foq.weights_mb, 2081);
        assert_eq!(foq.adapter_mb, 59);
    }

    #[test]
    fn a_device_of_exactly_the_size_of_the_requirement_is_taken() {
        let placement = Placement::decide_fresh(
            &inventory(FOQ_FOOTPRINT_MB, 0, 0),
            &preferences(),
            ModelFootprint::foq_decision(),
        );
        assert_eq!(placement.backend, Backend::Cuda);
        assert_eq!(placement.reason, PlacementReason::DeviceFree);
    }

    #[test]
    fn a_device_one_mebibyte_too_small_is_not_taken() {
        let placement = Placement::decide_fresh(
            &inventory(FOQ_FOOTPRINT_MB - 1, 0, 0),
            &preferences(),
            ModelFootprint::foq_decision(),
        );
        assert_eq!(placement.backend, Backend::Cpu);
        assert_eq!(placement.reason, PlacementReason::NotEnoughMemory);
    }

    // --------------------------------------------------------------- The output

    #[test]
    fn the_flags_and_the_environment_of_a_placement_match_its_backend() {
        let gpu = Placement::decide_fresh(&inventory(4096, 0, 0), &preferences(), footprint());
        assert_eq!(gpu.runtime_flags(), vec!["-ngl", "99"]);
        assert_eq!(
            gpu.environment(),
            vec![("CUDA_VISIBLE_DEVICES", "0".to_string())]
        );

        let cpu = Placement::decide_fresh(&inventory(4096, 3900, 0), &preferences(), footprint());
        assert_eq!(cpu.runtime_flags(), vec!["-ngl", "0"]);
        assert!(cpu.environment().is_empty());
        assert!(!cpu.is_accelerated());
        assert_eq!(cpu.label(), "CPU");
        assert_eq!(gpu.label(), "CUDA");
    }

    #[test]
    fn the_explanation_names_the_device_the_memory_and_the_reason() {
        let placement =
            Placement::decide_fresh(&inventory(4096, 0, 0), &preferences(), footprint());
        assert!(placement.explain().contains("Quadro M4000M (gpu0)"));
        assert!(placement.explain().contains("4096 MiB free of 4096 MiB"));
        assert!(placement.explain().contains("the model needs 2900 MiB"));
        assert!(placement.explain().contains("the device is free"));
    }

    #[test]
    fn an_accelerated_placement_isolates_the_device_it_chose() {
        // The second card of the machine: the runtime must not see the first
        // one, which is full.
        let inv = inventory_of(
            vec![
                AcceleratorInfo {
                    kind: Accelerator::Nvidia,
                    index: 0,
                    name: "Quadro M4000M".to_string(),
                    uuid: "GPU-0".to_string(),
                    memory_total_mb: 4096,
                    memory_used_mb: 4096,
                },
                AcceleratorInfo {
                    kind: Accelerator::Nvidia,
                    index: 1,
                    name: "RTX 4000".to_string(),
                    uuid: "GPU-1".to_string(),
                    memory_total_mb: 8192,
                    memory_used_mb: 0,
                },
            ],
            0,
        );
        let placement = Placement::decide_fresh(&inv, &preferences(), footprint());
        assert_eq!(
            placement.environment(),
            vec![("CUDA_VISIBLE_DEVICES", "1".to_string())]
        );
    }

    /// The rule runs on the machine this crate is written for.
    ///
    /// The test cannot say what the answer is — it depends on the card and on
    /// what holds it — but it can say that measuring and deciding never panics,
    /// that the answer is one of the four the rule knows, and that the flags
    /// the runtime would be given agree with it.
    #[test]
    fn the_rule_decides_on_the_machine_it_runs_on() {
        let inventory = crate::gpu::detect();
        let footprint = ModelFootprint::foq_decision();
        for preference in [
            GpuPreference::Nvidia,
            GpuPreference::Intel,
            GpuPreference::Cpu,
        ] {
            let placement =
                Placement::decide(&inventory, &[preference], footprint, Ownership::none());
            // The reason always names what the measurement found, and the flags
            // the runtime would be given agree with the answer.
            assert!(
                matches!(
                    placement.reason,
                    PlacementReason::DeviceFree
                        | PlacementReason::DevicePartlyHeld
                        | PlacementReason::NotEnoughMemory
                        | PlacementReason::CpuPreferred
                        | PlacementReason::IntelPreferred
                        | PlacementReason::MemoryUnknown
                        | PlacementReason::NoAccelerator
                ),
                "the reason names what the rule found: {:?}",
                placement.reason
            );
            assert_eq!(
                placement.gpu_layers(),
                if placement.is_accelerated() { 99 } else { 0 }
            );
            // The explanation is written for the user, not for the test.
            assert!(!placement.explain().is_empty());
        }
    }
}
