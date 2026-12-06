# The local decision model

`fs-rs` rates the criticality and the complexity of every upstream commit with
a model that runs on the machine of the user. The commits of a private fork
never leave it.

The model is [Foq](https://github.com/yohanargentina-oss/Foq) — a decision
engine, not a chat model. It answers with a letter, and it returns the
log-probability of every letter, which `fs-rs` calibrates into a confidence.

## The pieces

| Piece | Where |
|-------|-------|
| The runtime | `foq-llama-linux-x64.tar.gz` v1.0.5, the CUDA build of `llama-server` |
| The model | `~/.models/foq/foq-reflex-8b-pq2_0.gguf` (PQ2_0, 2.13 bpw) |
| The decision adapter | `~/.models/foq/foq_decision_8b.gguf` |
| The Python environment | `~/.local/share/foq/venv`, with the CUDA 12 wheels |
| The service | `~/.config/systemd/user/foq-server.service` |

The runtime needs the CUDA libraries of the environment, so the unit carries
the `LD_LIBRARY_PATH`:

```ini
[Service]
Type=simple
Environment=CUDA_VISIBLE_DEVICES=0
Environment=LD_LIBRARY_PATH=%h/.local/bin/foq-llama/foq-llama:%h/.local/share/foq/venv/lib/python3.13/site-packages/nvidia/cuda_runtime/lib:%h/.local/share/foq/venv/lib/python3.13/site-packages/nvidia/cublas/lib:%h/.local/share/foq/venv/lib/python3.13/site-packages/nvidia/cuda_nvrtc/lib
ExecStart=%h/.local/bin/foq-llama/foq-llama/llama-server -m %h/.models/foq/foq-reflex-8b-pq2_0.gguf --lora %h/.models/foq/foq_decision_8b.gguf -ngl 99 -c 4096 -b 2048 -ub 512 -np 1 --flash-attn on --port 8089 --host 127.0.0.1 --alias foq,foq-system1
Restart=on-failure
RestartSec=5
```

Start it:

```bash
systemctl --user daemon-reload
systemctl --user enable --now foq-server.service
```

Check it:

```bash
curl -s http://127.0.0.1:8089/health
curl -s http://127.0.0.1:8089/props | python3 -m json.tool | head
```

## The window of the runtime

`-np 1` is not a detail. The context window is shared between the slots of a
parallel server: with `-c 4096 -np 4` every slot gets 1024 tokens, and the
runtime refuses a prompt of 1380 tokens with

```text
request (1380 tokens) exceeds the available context size (1024 tokens)
```

The dashboard runs at most two ratings at a time, and every rating sends its
two requests one after the other, so one slot is enough — and it gives the
diff four times more room.

The client adapts to whatever the runtime reports, so a runtime with a
different window still works: it asks `/props` for the size and `/tokenize`
for the number of tokens, and it shortens the diff until the prompt fits. See
[ADR-06](../adr/ADR-06-context-fitted-prompts.md).

One slot also means one request at a time. The live tests of
`crates/fsrs-ai/tests/live_server.rs` take a lock before they talk to the
server, so they queue up instead of competing for the single slot: a
competition fills the queue of the server and every request waits for the
timeout of the client.

## The GPU

The decision model is placed by measurement, not by preference alone. The rule
is **Algorithm GPU-1**, and it runs in the order:

1. the accelerators are asked in the order the configuration prefers,
2. a device that nobody else holds is used — the model takes it whole,
3. a device that other programs hold is used when the memory that is left
   still holds the whole model,
4. a device that does not have room for the whole model is not used: the model
   runs on the CPU, where it is slower but it always fits.

The order of preference is the `gpu_preference` key of `config.toml`
(`["nvidia", "intel", "cpu"]` by default). See
[the configuration guide](02-configuration.md).

The model is offloaded whole or not at all: `-ngl 99` on an accelerator,
`-ngl 0` on the CPU. A model split between a card and the processor is slower
than either of the two and answers the same questions with the same weights,
so the dashboard never asks for it.

### What the rule compares against

The rule needs the memory of the model, and the weights are only a third of it:
the cache of the attention keys and values of the window of 4096 tokens, the
compute buffers of the batch and the allocations the runtime makes for itself
take the rest. `ModelFootprint::foq_decision()` names the parts and the
measured size of each:

| Part | MiB | Where the number comes from |
|------|-----|-----------------------------|
| The weights | 2081 | `foq-reflex-8b-pq2_0.gguf`, 2 182 184 640 bytes |
| The decision adapter | 59 | `foq_decision_8b.gguf`, 61 361 728 bytes |
| The key and value cache | 512 | the window of 4096 tokens of an eight billion parameter model |
| The compute buffers | 256 | the batch of 2048 and the unified batch of 512 |
| The headroom | 128 | the allocations the runtime makes for itself |
| **The model needs** | **3036** | `FOQ_FOOTPRINT_MB` |

### How the memory is read

`fsrs-ai::gpu` inspects the machine: it reads the NVIDIA devices through
`nvidia-smi`, the Intel devices through the render nodes in `/dev/dri`, and it
lists the processes that hold the NVIDIA device. A foreign process that holds
the GPU is a problem: the model must not share the device with an unrelated
service.

The integrated Intel GPU is not measured. `/dev/dri` reports the render nodes
and no memory, so the rule "is there room" cannot be evaluated for it: the
Intel GPU is chosen by the preference order alone.

The memory the model itself holds is not an occupation — a restart takes it
again. The dashboard did not start the server that serves the model, so it
recognises it by what it is: a process named `llama-server` or `foq` belongs to
the decision model, and it is not counted as a competitor.

Check who holds the card:

```bash
nvidia-smi --query-compute-apps=pid,process_name,used_memory --format=csv,noheader,nounits
```

Only `llama-server` of the `foq-server` service should be listed. A retired
`llama-oxcoder` service must stay stopped.

### When `nvidia-smi` fails

On a machine whose userspace and kernel module disagree, `nvidia-smi` answers
`Failed to initialize NVML: Driver/library version mismatch` while the CUDA
runtime runs the model. The rule then reads the information of the kernel
module:

```bash
cat /proc/driver/nvidia/gpus/*/information
```

and the placement records `PlacementReason::MemoryUnknown`: the preference
decided, the reading says the memory was not read. A driver mismatch is not a
reason to refuse to use a card that CUDA uses — and it is not a reason to
report a card that is not there.

### See the placement

```bash
cargo run -p fsrs-ai --example placement
```

The example prints the placement with its reading, the flags the runtime needs
and the environment it needs. With `--unit` it writes the systemd unit that
carries them, so the rule that the dashboard follows is the rule that starts
the runtime:

```bash
cargo run -p fsrs-ai --example placement -- --unit > ~/.config/systemd/user/foq-server.service
systemctl --user daemon-reload
systemctl --user restart foq-server.service
```

The header of the window shows the same thing: the device the model runs on and
the numbers the decision was taken from.

## The calibration

The profile has to match the runtime:

| `foq_profile` | Runtime | Temperature |
|---------------|---------|-------------|
| `lora` | started with `--lora` | 2.6353 |
| `bare` | started without the adapter | 3.6381 |

## Rate a commit from the command line

```bash
cargo run -p fsrs-ai --example benchmark -- /path/to/upstream HEAD 20
```

The report is written to standard output as JSON, one line per commit on
standard error. See the [benchmark report](../benchmarks/README.md).

## The forbidden model

The retired build `OxCoder-9B IQ4_XS` (`local/oxcoder-9b`) is not allowed to
run. Its service must stay stopped, and `fs-rs-acp` filters the identifier out
of the list of models that the user can pick, so it can never be selected for
an agent.
