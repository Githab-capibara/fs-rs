# 24. Place the decision model by measuring the accelerator

- **Status:** Accepted
- **Date:** 2026-12-06
- **Deciders:** @Githab-capibara
- **Related:** [ADR-05](ADR-05-foq-as-the-only-local-model.md),
  [design note 03 — the local decision model](../design/03-local-decision-model.md)

## Context

`fsrs-ai` measures the accelerators of the machine since the first version:
`gpu::detect` reads the NVIDIA devices, the Intel render nodes and the
processes that hold a device. The measurement was never used. The dashboard
starts, the worker asks the decision server for its slots, and the backend of
the model is never selected — the code path that reads `select_backend` on an
inventory had no caller at all. On this machine the consequence was visible:
`nvidia-smi` fails with a driver/library version mismatch, so a
measurement-first reading said "no GPU", and the only way the model ever ran
was the `-ngl 99` of the unit that starts the runtime by hand.

An accelerator is a shared resource. The desktop session, a browser and a game
hold memory on the same card, and the card of this machine — a Quadro M4000M
with 4 GiB — is small. The model needs about 3 GiB of it. A preference that is
followed blindly puts the model on a card that cannot hold it, and a card that
another program holds is not a free card.

## Decision

The placement of the model is a rule of the code — **Algorithm GPU-1** — not a
preference of the configuration and not a guess of the developer:

1. the accelerators are asked in the order the configuration prefers
   (`gpu_preference`, `["nvidia", "intel", "cpu"]` by default),
2. a device that nobody else holds is used — the model takes it whole,
3. a device that other programs hold is used when the memory that is left
   still holds the whole model,
4. a device that does not have room for the whole model is not used: the model
   runs on the CPU, where it is slower but it always fits.

Two devices of the same kind are compared by the memory that is left, so the
second card of a workstation is used when the first one is full.

The rule is `fsrs_ai::placement::Placement::decide(inventory, preference,
footprint, ownership)`. It is the only place that decides, and
`AcceleratorInventory::select_backend` is a thin wrapper over it so that there
is one code path and not two. A `Placement` carries the reading it was decided
from — the free memory, the memory held by other programs, the names of the
processes that hold it and the memory the model needs — because a placement is
a snapshot and a user who sees the model on the CPU wants to know why.

What the algorithm is not:

* it decides *where the model runs*, never how much of it runs there. A device
  is taken whole, with every layer offloaded (`-ngl 99`), or not at all
  (`-ngl 0`). A model split between a card and the processor is slower than
  either of the two and answers the same questions with the same weights.
* the integrated Intel GPU is not measured. `/dev/dri` reports the render
  nodes and no memory, so the rule "is there room" cannot be evaluated for it:
  the Intel GPU is chosen by the preference order alone, and the reading says
  why.

The memory that the model itself holds is not an occupation. The dashboard does
not start the server that serves the model, so it recognises it by what it is
(`Ownership::RuntimeProcess` matches a `llama-server` or a `foq` process), and
a launcher that starts the server itself knows the process by its identifier
(`Ownership::Process`). A restart takes that memory again, so it is memory that
is available and not memory that is held.

When the memory of the device cannot be read — `nvidia-smi` through NVML
fails, which is the case of this machine while CUDA works — the rule falls
back to the information of the kernel module in
`/proc/driver/nvidia/gpus`, and when that fails too it follows the preference
and records `PlacementReason::MemoryUnknown`. A driver mismatch is not a
reason to refuse to use a card that the CUDA runtime of the machine uses.

The footprint the rule compares against is
`ModelFootprint::foq_decision()` — 3036 MiB: the weights of
`foq-reflex-8b-pq2_0.gguf` (2081 MiB), the decision adapter (59 MiB), the key
and value cache of the window of 4096 tokens (512 MiB), the compute buffers of
the batch of 2048 (256 MiB) and 128 MiB of headroom for the allocations the
runtime makes for itself. The numbers are measured where the runtime is
installed, so the rule is written for the model that is actually served.

`crates/fsrs-ai/examples/placement.rs` prints the placement with its reading
and its flags, and with `--unit` writes the systemd unit that carries them, so
the rule that the dashboard follows is the rule that starts the runtime.

## Consequences

- **Easier:** the model runs on the GPU when the GPU can hold it and on the
  CPU when it cannot, and the header of the window says which one it is with
  the numbers that decided it. The example turns the decision into the unit of
  the runtime, so the algorithm manages the launch and not only the report.
  A card whose memory cannot be read no longer counts as a card that is absent.
- **Harder:** the placement is a snapshot: a device that was free when it was
  taken can be full a minute later, so the runtime decides its own fate at
  launch. The footprint is a constant of the code — a model with a different
  size, a different window or a second adapter has to change it.
- **Given up:** the split of the layers. The model is offloaded whole or not
  at all, which is why a card with 1 GiB free runs the model on the CPU and
  not on the one layer of the model that fits.
- **Migration:** none. The unit of the machine already starts the runtime with
  the flags the rule produces, and the dashboard only reports what the rule
  decides; it does not start the server itself.

## Alternatives considered

- **Option A:** follow `gpu_preference` alone and use the first device of the
  preferred kind. Rejected: it puts the model on a card that cannot hold it,
  and the failure arrives as a refused allocation at runtime instead of a
  placement the user can read.
- **Option B:** offload as many layers as fit (`-ngl` proportional to the free
  memory). Rejected: a split model is slower than either end and needs a
  measurement the driver does not offer for the card of this machine.
- **Option C:** measure the memory with NVML only and fall back to the CPU.
  Rejected: this is the behaviour that broke the dashboard. NVML fails while
  CUDA works, so the measurement has to have more than one source.
- **Option D:** size the footprint from the parameters of the model file alone.
  Rejected: the weights are one third of the memory the runtime holds, so the
  rule would have declared a card free that the runtime then refused.