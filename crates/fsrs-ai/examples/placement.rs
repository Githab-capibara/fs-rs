//! Decide where the decision model runs, and print the launch that follows.
//!
//! Algorithm GPU-1 ([`fsrs_ai::placement`]) measures the accelerators of the
//! machine and places the model on the first device that has room for the
//! whole of it. This tool is the answer, written out as the flags and the
//! environment the runtime needs — the ones `foq-server.service` carries.
//!
//! ```bash
//! cargo run -p fsrs-ai --example placement
//! ```
//!
//! prints the decision and the `-ngl` the runtime has to use. With `--unit`
//! the same decision is written as the user unit that starts the model, ready
//! to be installed:
//!
//! ```bash
//! cargo run -p fsrs-ai --example placement -- --unit \
//!     > ~/.config/systemd/user/foq-server.service
//! systemctl --user daemon-reload
//! systemctl --user restart foq-server.service
//! ```
//!
//! The unit is only rewritten when the decision changed: a service that already
//! holds the device is left alone, because the placement of a model that runs
//! is the placement it already has.

use std::path::PathBuf;

use fsrs_ai::gpu::detect;
use fsrs_ai::placement::{ModelFootprint, Ownership, Placement};
use fsrs_core::{GpuPreference, config};

/// The default order of the accelerators, the one the configuration documents.
fn default_preferences() -> Vec<GpuPreference> {
    vec![
        GpuPreference::Nvidia,
        GpuPreference::Intel,
        GpuPreference::Cpu,
    ]
}

/// Read the order of the accelerators from the configuration of the user.
fn preferences() -> Vec<GpuPreference> {
    let path = config::default_path();
    config::load(&path)
        .map(|settings| settings.gpu_preference)
        .unwrap_or_else(|_| default_preferences())
}

/// The paths of the runtime, the weights and the adapter, as the unit uses.
fn model_paths() -> (PathBuf, PathBuf, PathBuf) {
    let home = config::home_dir();
    (
        home.join(".local/bin/foq-llama/foq-llama/llama-server"),
        home.join(".models/foq/foq-reflex-8b-pq2_0.gguf"),
        home.join(".models/foq/foq_decision_8b.gguf"),
    )
}

fn main() {
    let unit = std::env::args().any(|argument| argument == "--unit");

    let inventory = detect();
    let preference = preferences();
    let footprint = ModelFootprint::foq_decision();
    // The server of the model is a process of this machine, and its memory is
    // memory that a restart takes again.
    let placement = Placement::decide(
        &inventory,
        &preference,
        footprint,
        Ownership::RuntimeProcess,
    );

    println!("{}", placement.explain());
    for (name, value) in placement.environment() {
        println!("{name}={value}");
    }
    println!("flags: {}", placement.runtime_flags().join(" "));

    if !unit {
        return;
    }
    print!("{}", render_unit(&placement));
}

/// The user unit that starts the model where the placement put it.
fn render_unit(placement: &Placement) -> String {
    let (server, weights, adapter) = model_paths();
    let mut environment = String::from(
        "Environment=LD_LIBRARY_PATH=%h/.local/bin/foq-llama/foq-llama:%h/.local/share/foq/venv/lib/python3.13/site-packages/nvidia/cuda_runtime/lib:%h/.local/share/foq/venv/lib/python3.13/site-packages/nvidia/cublas/lib:%h/.local/share/foq/venv/lib/python3.13/site-packages/nvidia/cuda_nvrtc/lib\n",
    );
    for (name, value) in placement.environment() {
        environment.push_str(&format!("Environment={name}={value}\n"));
    }
    format!(
        "\
[Unit]
Description=Foq local decision model (llama.cpp PQ2_0 runtime)
Documentation=https://github.com/yohanargentina-oss/Foq
After=network-online.target

[Service]
Type=simple
# {explanation}
{environment}ExecStart={server} -m {weights} --lora {adapter} {flags} -c 4096 -b 2048 -ub 512 -np 1 --flash-attn on --port 8089 --host 127.0.0.1 --alias foq,foq-system1
Restart=on-failure
RestartSec=5
TimeoutStartSec=300

[Install]
WantedBy=default.target
",
        explanation = placement.explain(),
        environment = environment,
        server = server.display(),
        weights = weights.display(),
        adapter = adapter.display(),
        flags = placement.runtime_flags().join(" "),
    )
}
