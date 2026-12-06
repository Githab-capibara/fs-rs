# `fsrs-ai`

The client of the local decision model. Foq is a decision engine, not a chat
model: it answers with a letter and returns the log-probability of every
letter, which this crate turns into a calibrated confidence.

The model does nothing else. It never writes code and never talks to the
agents — it only answers the two questions about a commit: how critical it is
and how complex its port is.

| Module | Content |
|--------|---------|
| [`schema`](src/schema.rs) | The two decision schemas: `criticality` and `complexity`, five lettered options each, and the prompt layout of the reference implementation |
| [`prompt`](src/prompt.rs) | The context of a commit: the metadata, the list of the touched files and the truncated diff |
| [`calibration`](src/calibration.rs) | The temperature scaling of the raw log-probabilities: `T = 2.6353` for the model with the adapter, `T = 3.6381` for the bare model |
| [`client`](src/client.rs) | The HTTP client: one connection to the runtime for every question, the request, the answer, the fitting of the prompt into the window of the runtime, and the body of a refused request |
| [`gpu`](src/gpu.rs) | The accelerators of the machine: the NVIDIA devices through `nvidia-smi` and through the kernel module of `/proc`, the Intel devices and the processes that hold the GPU |
| [`placement`](src/placement.rs) | Where the model runs — [Algorithm GPU-1](#algorithm-gpu-1): the rule that compares the memory of the card with the footprint of the model, and the reading that explains the answer |

| Tool | What it does |
|------|--------------|
| [`examples/benchmark.rs`](examples/benchmark.rs) | Rates the commits of a repository and writes the report as JSON |
| [`examples/slot-probe.rs`](examples/slot-probe.rs) | Measures the server of the model: the number of its slots, and the time of the requests one after another against the time of the requests in parallel |
| [`examples/placement.rs`](examples/placement.rs) | Shows where the decision model runs and why, the flags and the environment the runtime needs; `--unit` writes the systemd unit that carries them |

```bash
cargo run -p fsrs-ai --example benchmark -- /path/to/upstream HEAD 60 \
    > report.json
```

| Benchmark | What it measures |
|-----------|------------------|
| [`benches/context.rs`](benches/context.rs) | The fitting of a prompt into the window: the estimate against the binary search it replaced — the calls to the runtime and the time |
| [`benches/json.rs`](benches/json.rs) | The two serializers of the crate against each other — the body of a request with the diff of a commit |

```bash
cargo bench -p fsrs-ai --bench context
cargo bench -p fsrs-ai --bench json
```

| Test suite | What it covers |
|------------|----------------|
| [`tests/prompt_conformance.rs`](tests/prompt_conformance.rs) | The prompt against the fixture of the reference Python implementation — a drift would silently degrade every decision |
| [`tests/sonic_conformance.rs`](tests/sonic_conformance.rs) | The two serializers of the crate against each other — the fast one has to write and read exactly what the general purpose one does |
| [`tests/live_server.rs`](tests/live_server.rs) | The client against a running Foq server: the answers, the context fitting, the refused request. The tests skip themselves when no server listens, and they take the single slot of the server one after another |

A `Placement` is a snapshot: it carries the memory the decision was taken from
— the total memory of the device, what other programs hold, the names and the
memory of the processes that hold it, and the memory the model needs. The
header of the dashboard shows the device it names and the numbers behind the
answer, so a user whose model runs on the processor sees why instead of
wondering.

## Algorithm GPU-1

An accelerator is a shared resource, and the card of the machine that this
crate was written for holds about 4 GiB. The model needs about 3 GiB of it. The
placement is therefore a rule of the code and not a preference that is followed
blindly:

1. the accelerators are asked in the order the configuration prefers —
   `gpu_preference`, `["nvidia", "intel", "cpu"]` by default,
2. a device that nobody else holds is used — the model takes it whole,
3. a device that other programs hold is used when the memory that is left
   still holds the whole model,
4. a device that does not have room for the whole model is not used: the model
   runs on the CPU, where it is slower but it always fits.

Two devices of the same kind are compared by the memory that is left, so the
second card of a workstation is used when the first one is full.

The rule decides *where* the model runs, never *how much* of it runs there: a
device is taken whole, with every layer offloaded (`-ngl 99`), or not at all
(`-ngl 0`). A model split between a card and the processor is slower than
either of the two and answers the same questions with the same weights.

| Part | MiB | Where the number comes from |
|------|-----|-----------------------------|
| The weights | 2081 | `foq-reflex-8b-pq2_0.gguf`, 2 182 184 640 bytes |
| The decision adapter | 59 | `foq_decision_8b.gguf`, 61 361 728 bytes |
| The key and value cache | 512 | the window of 4096 tokens of an eight billion parameter model |
| The compute buffers | 256 | the batch of 2048 and the unified batch of 512 |
| The headroom | 128 | the allocations the runtime makes for itself |
| **The model needs** | **3036** | `ModelFootprint::foq_decision()`, `FOQ_FOOTPRINT_MB` |

The memory the model itself holds is not an occupation: the dashboard does not
start the server that serves the model, so it recognises it by what it is
(`Ownership::RuntimeProcess` matches a `llama-server` or a `foq` process), and
a restart takes that memory again.

The measurement has more than one source. `nvidia-smi` through NVML does not
initialise on a machine whose userspace and kernel module disagree — which is
the machine this crate was written for, while its CUDA runtime runs the model
— so the rule falls back to the information of the kernel module in
`/proc/driver/nvidia/gpus`. When that fails too, it follows the preference and
records `PlacementReason::MemoryUnknown`.

```bash
cargo run -p fsrs-ai --example placement
```

```text
CUDA: Quadro M4000M (gpu0) — the memory of the device could not be read, so the preference decided
CUDA_VISIBLE_DEVICES=0
flags: -ngl 99
```

## The calls to the runtime

The runtime is asked four times for one rating, measured against the live
server:

| Question | Calls |
|----------|-------|
| The criticality of a commit | 1 |
| The complexity of the same commit | 1 |
| The whole rating | 4 (the window, the count, two completions) |

The client keeps one connection to the runtime, remembers the size of the
window and remembers the context it already fitted, so a series of commits
asks the runtime once for its properties instead of once per commit.

The number of the slots of the runtime — the number of the requests it serves
at the same time — comes from the same answer, so it costs no extra call. The
dashboard never keeps more ratings in flight than the runtime has slots: a
request that waits in the queue of the runtime waits for the model anyway.

The runtime closes the idle connections of its pool. A question that is sent
on such a connection fails before it reaches the server, so the client
repeats it once on a fresh connection. Only a connection that was closed is
worth another attempt: a server that does not listen, an answer that was
refused and a question that ran out of time are not.

## Related documents

| Document | Purpose |
|----------|---------|
| [ADR-05](../../docs/adr/ADR-05-foq-as-the-only-local-model.md) | Why Foq, and why it is the only model |
| [ADR-06](../../docs/adr/ADR-06-context-fitted-prompts.md) | How the prompt is fitted into the window of the runtime |
| [ADR-10](../../docs/adr/ADR-10-the-decision-server-is-asked-four-times.md) | Why the server is asked four times per rating and not thirty |
| [ADR-24](../../docs/adr/ADR-24-place-the-model-by-measuring-the-accelerator.md) | How the placement of the model is decided: Algorithm GPU-1 |
| [Design note — the decision model](../../docs/design/03-local-decision-model.md) | The schemas, the prompt, the calibration, the calls to the runtime, where the model runs |
| [Guide — the local decision model](../../docs/guides/03-local-decision-model.md) | The runtime, the GPU and the calibration profiles |
| [Benchmark report](../../docs/benchmarks/README.md) | The measured numbers of 60 real commits |
