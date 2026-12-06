# 03. The local decision model

- **Status:** Design note
- **Date:** 2026-11-09
- **Deciders:** @Githab-capibara
- **Researcher:** fs-rs
- **Purpose:** Explain how the criticality and the complexity of a commit are produced.
- **Feeds into:** [ADR-05](../adr/ADR-05-foq-as-the-only-local-model.md), [ADR-06](../adr/ADR-06-context-fitted-prompts.md), [ADR-24](../adr/ADR-24-place-the-model-by-measuring-the-accelerator.md)

## The task

The model answers exactly two questions about an upstream commit:

1. how **critical** is this commit for the fork?
2. how **complex** is the port of this commit into the fork?

Both questions are answered with one of five letters, and each letter carries a
description that is shown to the model:

| Letter | Criticality | Complexity |
|--------|-------------|------------|
| A | Critique — breaks the project, loses data, security hole | Expert — architectural rewrite |
| B | Élevée — major breakage that the user sees | Hard — risky cross-cutting change |
| C | Moyenne — bug fix or notable change of behaviour | Medium — several files, some design |
| D | Facile — local change, no design decision | Easy — local change, no design decision |
| E | Négligeable — trivial and isolated | Trivial — trivial and isolated |

The letters are mapped onto the domain types of `fsrs-core`: `Criticality` and
`Complexity`. The dashboard shows them as a badge — `C`, `H`, `M`, `L`, `T` for
the criticality and `T`, `E`, `M`, `H`, `X` for the complexity.

## The prompt

The prompt is byte-for-byte identical to the one of the reference Python
implementation of Foq. `crates/fsrs-ai/tests/prompt_conformance.rs` compares it
against a fixture that was produced by the reference, so a change of the prompt
that breaks the fine-tuning is caught by the test suite.

The context that is embedded in the prompt describes the commit passively:

```text
Commit: 39886c0cb34453cda21163df0c0c76fc9c011a21
Auteur: Thomas McCombs <tmccombs@users.noreply.github.com>
Date: 1762280000
Fichiers modifiés: 12 (+340 -58)
  - src/cli.rs
  - src/config.rs
Titre: Merge pull request #2219 from tmccombs/release-10.5.2
Description:
Release 10.5.2

Diff:
diff --git a/src/cli.rs b/src/cli.rs
...
```

The text is wrapped in a `<donnees>` block, and the four control markers that
could be used to escape the block are removed first.

## The answer and the calibration

The runtime returns, for the single generated token, the log-probability of
every candidate letter. The client takes the best log-probability of every
letter and turns them into a distribution with a softmax.

The raw logits of the model are systematically overconfident, so they are
calibrated with a temperature:

| Profile | Temperature | Runtime |
|---------|-------------|---------|
| `lora` | 2.6353 | the model with the decision adapter `foq_decision_8b.gguf` |
| `bare` | 3.6381 | the model alone |

The profile is explicit in the configuration (`foq_profile = "lora"`), because
the two temperatures are fitted for two different runtimes.

A decision whose calibrated confidence is below `min_confidence` (0.8 by
default) is flagged `needs_review`. The measured confidences of the benchmark
stay below that threshold, so in practice every rating is flagged: the model
orders the work, it does not decide it.

## The context window

The prompt has to fit into the window of the runtime. The window is not a
constant: it depends on how the runtime was started, and it is shared between
the slots of a parallel server.

The client therefore asks the runtime:

* `/props` → the size of the window, remembered after the first answer,
* `/tokenize` → the exact number of tokens of a prompt.

The window is asked once per process: the dashboard keeps one client of the
runtime and shares it between every rating, so the second commit does not ask
the runtime how big its window is. The client also keeps the connection to
the runtime open, so the questions of a series of commits travel over one
connection instead of a new one each.

When the prompt does not fit, the context is cut from its end — the diff is
shortened first, the metadata of the commit survives — until the prompt fits.
The cut is marked with `… (contexte tronqué)`. The length of the longest
fitting prefix is estimated from the number of tokens of the whole context and
then corrected: the estimate is asked of the runtime once, the corrections are
asked a few more times, and the prompt uses as much of the window as it can.
See [ADR-06](../adr/ADR-06-context-fitted-prompts.md).

A commit is rated twice — once for the criticality, once for the complexity —
and both questions read the same context. The fitted context is therefore
remembered by the client, and the second question of a commit asks the runtime
nothing at all.

The number of calls to the runtime for one rating, measured against the live
server:

| Question | Calls |
|----------|-------|
| The criticality of a commit | 1 |
| The complexity of the same commit | 1 |
| The whole rating | 4 (the window, the count, two completions) |

## The runtime

The model is served by the CUDA build of `llama-server` that ships with Foq:

```text
llama-server -m ~/.models/foq/foq-reflex-8b-pq2_0.gguf \
             --lora ~/.models/foq/foq_decision_8b.gguf \
             -ngl 99 -c 4096 -b 2048 -ub 512 -np 1 \
             --flash-attn on --port 8089 --host 127.0.0.1 \
             --alias foq,foq-system1
```

`-np 1` matters: with four slots the window of 4096 tokens is shared between
them and every slot only gets 1024 tokens. The dashboard runs at most two
ratings at a time and each rating sends its requests one after the other, so a
second slot buys nothing.

The single slot is also why the timeout of a request cannot be short: the
request that arrives while another one is being served waits for its turn, and
its own clock already runs. `FoqClient::new` therefore defaults to 120 seconds,
the same value that the configuration documents for `foq_timeout_secs`.

The service is a user unit, `foq-server.service`, and it is the only process
that holds the discrete GPU.

## Where the model runs: Algorithm GPU-1

The decision model is the only workload of `fs-rs` that needs an accelerator,
and an accelerator is a shared resource. The placement is therefore a rule of
the code, `fsrs_ai::placement::Placement::decide`, and not a preference that is
followed blindly:

1. the accelerators are asked in the order the configuration prefers —
   `gpu_preference`, `["nvidia", "intel", "cpu"]` by default,
2. a device that nobody else holds is used: the model takes it whole,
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

The memory the rule compares against is the footprint of the served model,
`ModelFootprint::foq_decision()` — 3036 MiB:

| Part | MiB | Where the number comes from |
|------|-----|-----------------------------|
| The weights | 2081 | `foq-reflex-8b-pq2_0.gguf`, 2 182 184 640 bytes |
| The decision adapter | 59 | `foq_decision_8b.gguf`, 61 361 728 bytes |
| The key and value cache | 512 | the window of 4096 tokens of an eight billion parameter model |
| The compute buffers | 256 | the batch of 2048 and the unified batch of 512 |
| The headroom | 128 | the allocations the runtime makes for itself |

The measurement has more than one source, and that is deliberate:
`nvidia-smi` through NVML does not initialise on this machine — the kernel
module is 580.178.04 and the userspace is 580.196 — while the CUDA runtime of
the same machine runs the model. The rule therefore falls back to the
information of the kernel module in `/proc/driver/nvidia/gpus`, and when that
fails too it follows the preference and records
`PlacementReason::MemoryUnknown`. A driver mismatch is not a reason to refuse a
card that CUDA uses.

The memory the model itself holds is not an occupation. The dashboard does not
start the server that serves the model, so it recognises it by what it is:
`Ownership::RuntimeProcess` matches a `llama-server` or a `foq` process, and a
launcher that starts the server itself knows the process by its identifier.

A `Placement` carries the reading it was decided from — the total memory of the
device, the memory other programs hold, the names of the processes that hold it
and the memory the model needs — and turns it into one line for the header of
the window with `explain()`, into the flags of the runtime with
`runtime_flags()` and into the environment of the runtime with `environment()`
(a placement on the second card restricts what the runtime sees to that card).
See [ADR-24](../adr/ADR-24-place-the-model-by-measuring-the-accelerator.md).

## The two requests

A rating is two requests: one for the criticality, one for the complexity. The
schema is the only difference between them. The calibration of the two
answers is independent.
