#!/usr/bin/env python3
"""Benchmark two versions of the book with the same harness, in interleaved runs.

    python3 scripts/compare.py                     # the version before the optimisation vs. now
    python3 scripts/compare.py --base HEAD         # a commit vs. the working tree

The base commit is checked out into target/compare/base with the benches/, Cargo.toml and
Cargo.lock of the working tree, so only src/ differs. Runs alternate (before-after, after-before,
...) because the speed of a busy machine drifts. Standard library only.
"""

import argparse
import csv
import io
import json
import os
import platform
import shutil
import statistics
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
METRICS = ["mean", "batch_p50", "batch_p99", "single_p50", "single_p99", "single_p999"]


def output(*command: str, cwd: Path = ROOT) -> str:
    return subprocess.run(command, cwd=cwd, check=True, capture_output=True, text=True).stdout


def last_commit_before_optimisation() -> str:
    """The parent of the commit that added src/queue.rs. Needs the full history."""
    added = output("git", "log", "--diff-filter=A", "--format=%H", "--", "src/queue.rs").split()
    return output("git", "rev-parse", f"{added[-1]}^").strip()


def prepare_base(commit: str) -> Path:
    base = ROOT / "target/compare/base"
    shutil.rmtree(base, ignore_errors=True)
    base.mkdir(parents=True)
    archive = subprocess.run(
        ["git", "archive", commit, "src", "rust-toolchain.toml"],
        cwd=ROOT, check=True, capture_output=True,
    ).stdout
    subprocess.run(["tar", "-x", "-C", str(base)], input=archive, check=True)
    shutil.copytree(ROOT / "benches", base / "benches")
    for name in ("Cargo.toml", "Cargo.lock"):
        shutil.copy(ROOT / name, base / name)
    return base


def build(source: Path, bench: str) -> str:
    """Builds a benchmark and returns the path of its binary."""
    lines = output(
        "cargo", "bench", "--locked", "--bench", bench, "--no-run", "--message-format=json",
        cwd=source,
    ).splitlines()
    messages = (json.loads(line) for line in lines)
    return next(
        m["executable"] for m in messages
        if m.get("executable") and m["target"]["name"] == bench
    )


def latency(binary: str) -> dict[tuple[str, str], float]:
    """Results by (scenario, metric). The fingerprint is compared by the caller."""
    rows = list(csv.DictReader(io.StringIO(output(binary, "--bench", "--csv"))))
    return {(r["scenario"], k): r[k] if k == "fingerprint" else float(r[k])
            for r in rows for k in [*METRICS, "fingerprint"]}


def criterion(binary: str, work: Path) -> dict[tuple[str, str], float]:
    """Median ns per operation by (benchmark, "median")."""
    shutil.rmtree(work, ignore_errors=True)
    work.mkdir(parents=True)
    subprocess.run(
        [binary, "--bench", "--noplot"], cwd=work, check=True, capture_output=True,
        env={**os.environ, "CRITERION_HOME": str(work)},
    )
    results = {}
    for path in sorted(work.glob("**/new/estimates.json")):
        info = json.loads((path.parent / "benchmark.json").read_text())
        median = json.loads(path.read_text())["median"]["point_estimate"]
        name = info["full_id"].removeprefix("book/")
        results[name, "median"] = median / info["throughput"]["Elements"]
    return results


def table(title: str, before: list[dict], after: list[dict]) -> None:
    print(f"\n{title}, ns per operation: median of the runs (lowest to highest)\n")
    print("| Workload | Metric | Before | After | Change |\n|---|---|---:|---:|---:|")
    for key in before[0]:
        if key[1] == "fingerprint":
            continue
        cells, medians = [], []
        for runs in (before, after):
            values = [run[key] for run in runs]
            medians.append(statistics.median(values))
            cells.append(f"{medians[-1]:.1f} ({min(values):.1f} to {max(values):.1f})")
        change = 100 * (medians[1] / medians[0] - 1)
        print(f"| {key[0]} | {key[1]} | {cells[0]} | {cells[1]} | {change:+.0f}% |")


def first_line(*command: str) -> str:
    try:
        return output(*command).splitlines()[0]
    except (OSError, subprocess.CalledProcessError, IndexError):
        return "unknown"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--base", help="commit to compare with")
    parser.add_argument("--rounds", type=int, default=7)
    args = parser.parse_args()

    args.base = args.base or last_commit_before_optimisation()

    sources = [prepare_base(args.base), ROOT]
    latency_bins = [build(source, "latency") for source in sources]
    book_bins = [build(source, "book") for source in sources]

    cpu = first_line("sysctl", "-n", "machdep.cpu.brand_string")
    if cpu == "unknown":
        cpu = platform.processor() or platform.machine()
    print(f"CPU: {cpu}, {os.cpu_count()} cores; OS: {platform.platform()}")
    print(f"Compiler: {first_line('rustc', '--version')}; cargo bench profile, default flags")
    if sys.platform == "darwin":
        print(f"Power: {first_line('pmset', '-g', 'batt')}")
    print(f"Before: {output('git', 'rev-parse', '--short', args.base).strip()}, after: working tree")

    loads = [os.getloadavg()[0]]
    latencies: list[list[dict]] = [[], []]
    medians: list[list[dict]] = [[], []]
    for round_number in range(args.rounds):
        for side in (0, 1) if round_number % 2 == 0 else (1, 0):
            latencies[side].append(latency(latency_bins[side]))
            medians[side].append(criterion(book_bins[side], ROOT / "target/compare/criterion"))
            loads.append(os.getloadavg()[0])
        print(f"round {round_number + 1} of {args.rounds} done", file=sys.stderr)

    fingerprints = {
        tuple(value for key, value in run.items() if key[1] == "fingerprint")
        for run in latencies[0] + latencies[1]
    }
    if len(fingerprints) != 1:
        sys.exit(f"the two versions produced different fills: {fingerprints}")
    print(f"Rounds: {args.rounds}; 1-minute load average {min(loads):.1f} to {max(loads):.1f}")
    print("Both versions produced the same fills and final book in every run.")
    table("Latency run", *latencies)
    table("Criterion", *medians)


if __name__ == "__main__":
    main()
