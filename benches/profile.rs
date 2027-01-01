//! Profiles the replay of one scenario with macOS's own `sample` tool and writes a flamegraph.
//! Needs no root and nothing installed. Only the measured operations are kept, not the warm-up.
//!
//! `cargo bench --bench profile -- medium target/flamegraph.svg`
//!
//! On Linux, run the benchmark binary under `perf record` instead.

mod common;

use std::collections::HashMap;
use std::env;
use std::error::Error;
use std::fs::{self, File};
use std::hint::black_box;
use std::process::{self, Command, Stdio};

use common::{Op, SCENARIOS, apply, warmed_book, workload};
use inferno::collapse::Collapse;
use inferno::collapse::sample::{Folder, Options as FolderOptions};
use inferno::flamegraph;
use orderbook::{Fill, OrderBook};

const SECONDS: &str = "15";

fn main() -> Result<(), Box<dyn Error>> {
    // Cargo adds `--bench` to the arguments.
    let args: Vec<String> = env::args().filter(|arg| !arg.starts_with("--")).collect();
    let [_, name, svg] = args.as_slice() else {
        return Err("usage: cargo bench --bench profile -- <scenario> <output.svg>".into());
    };
    let scenario = SCENARIOS
        .into_iter()
        .find(|scenario| scenario.name == name)
        .ok_or("unknown scenario")?;
    let workload = workload(scenario, 640_000);
    let mut fills = Vec::with_capacity(1_024);

    let raw = env::temp_dir().join(format!("orderbook-profile-{}.txt", process::id()));
    let mut sampler = Command::new("sample")
        .args([&process::id().to_string(), SECONDS, "1", "-mayDie", "-file"])
        .arg(&raw)
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    while sampler.try_wait()?.is_none() {
        let mut book = warmed_book(&workload);
        replay(&mut book, &workload.measured, &mut fills);
    }

    let mut options = FolderOptions::default();
    options.no_modules = true;
    let mut collapsed = Vec::new();
    Folder::from(options).collapse_file(Some(&raw), &mut collapsed)?;
    fs::remove_file(&raw)?;
    let stacks = readable_stacks(&String::from_utf8(collapsed)?)?;
    report_self_time(&stacks);

    let mut options = flamegraph::Options::default();
    options.title = format!("orderbook-rs, mixed workload, {name}");
    let lines: Vec<String> = stacks
        .iter()
        .map(|(stack, samples)| format!("{stack} {samples}"))
        .collect();
    flamegraph::from_lines(
        &mut options,
        lines.iter().map(String::as_str),
        File::create(svg)?,
    )?;
    println!("flamegraph: {svg}");
    Ok(())
}

/// Root of the stacks that are kept.
#[inline(never)]
fn replay(book: &mut OrderBook, ops: &[Op], fills: &mut Vec<Fill>) {
    for &op in ops {
        apply(book, op, fills);
        black_box(&*fills);
    }
}

/// Collapsed stacks from `replay` inwards, with demangled names and equal stacks merged.
fn readable_stacks(collapsed: &str) -> Result<Vec<(String, u64)>, Box<dyn Error>> {
    let mut merged: HashMap<String, u64> = HashMap::new();
    for line in collapsed.lines() {
        let (stack, samples) = line.rsplit_once(' ').ok_or("malformed stack")?;
        let names: Vec<String> = stack.split(';').map(readable_name).collect();
        if let Some(root) = names.iter().position(|name| name == "profile::replay") {
            *merged.entry(names[root..].join(";")).or_default() += samples.parse::<u64>()?;
        }
    }
    let mut stacks: Vec<_> = merged.into_iter().collect();
    stacks.sort();
    Ok(stacks)
}

/// `<std::HashMap<K, V>>::insert` as `std::HashMap::insert`.
fn readable_name(symbol: &str) -> String {
    let full = format!("{:#}", rustc_demangle::demangle(symbol));
    let kept_depth = i32::from(full.starts_with('<'));
    let (mut depth, mut name, mut previous) = (0, String::new(), ' ');
    for char in full.chars() {
        match char {
            '<' => depth += 1,
            '>' if previous != '-' => depth -= 1,
            _ if depth <= kept_depth => name.push(char),
            _ => {}
        }
        previous = char;
    }
    name.replace(';', ",")
}

/// Where the processor was: samples by innermost function.
fn report_self_time(stacks: &[(String, u64)]) {
    let mut by_function: HashMap<&str, u64> = HashMap::new();
    for (stack, samples) in stacks {
        let innermost = stack.rsplit(';').next().unwrap_or(stack);
        *by_function.entry(innermost).or_default() += samples;
    }
    let total: u64 = by_function.values().sum();
    let mut by_function: Vec<_> = by_function.into_iter().collect();
    by_function.sort_by_key(|&(name, samples)| (std::cmp::Reverse(samples), name));
    println!("{total} samples; self time by function:");
    for (name, samples) in by_function.into_iter().take(12) {
        println!("  {:>5.1}%  {name}", 100.0 * samples as f64 / total as f64);
    }
}
