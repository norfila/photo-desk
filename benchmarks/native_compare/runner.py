"""Compare language probes with counterbalanced, warm-cache repetitions.

The probes have the same command-line/JSON protocol:
  probe.exe --ready
    {"mode": "ready"}
  probe.exe --decode IMAGE [IMAGE ...]
    {"mode": "decode", "images": [{"path": "...", "width": 6000,
      "height": 4000, "decode_ms": 123.4, "checksum": 123}],
      "total_ms": 123.4}

No viewer UI is created. All timings exclude compilation and include fresh
process launches. Disk cache is deliberately warmed, not flushed.
"""

from __future__ import annotations

import argparse
import datetime as dt
import itertools
import json
import os
from pathlib import Path
import platform
import statistics
import subprocess
import sys
import time
from typing import Any


ROOT = Path(__file__).resolve().parents[2]
DEFAULT_FIXTURES = (
    ROOT / ".benchmark-fixtures" / "v1-jpeg-24mp.jpg",
    ROOT / ".benchmark-fixtures" / "v1-jpeg-48mp.jpg",
    ROOT / ".benchmark-fixtures" / "v1-jpeg-96mp.jpg",
    ROOT / ".benchmark-fixtures" / "v1-tiff-24mp.tif",
)


def summary(values: list[float]) -> dict[str, float]:
    return {
        "median": statistics.median(values),
        "min": min(values),
        "max": max(values),
    }


def launch(command: list[str], arguments: list[str], timeout: float) -> dict[str, Any]:
    start = time.perf_counter_ns()
    # No shell or visible console. The same parent measures every launch.
    creationflags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    process = subprocess.Popen(
        [*command, *arguments],
        stdout=subprocess.PIPE,
        stderr=subprocess.PIPE,
        text=True,
        encoding="utf-8",
        creationflags=creationflags,
    )
    assert process.stdout is not None
    # The probes each emit exactly one complete result line before exiting.
    # communicate() supplies a bounded timeout; first-line time is not available
    # from it, so a tiny reader thread captures the result as soon as it arrives.
    import threading

    result_line: list[tuple[str, int]] = []

    def read_result() -> None:
        result_line.append((process.stdout.readline(), time.perf_counter_ns()))

    reader = threading.Thread(target=read_result, daemon=True)
    reader.start()
    try:
        reader.join(timeout)
        if reader.is_alive():
            raise subprocess.TimeoutExpired(process.args, timeout)
        code = process.wait(timeout=timeout)
    except subprocess.TimeoutExpired:
        process.kill()
        process.wait()
        raise RuntimeError(f"Probe timed out: {command} {arguments}") from None
    end = time.perf_counter_ns()
    assert process.stderr is not None
    error = process.stderr.read()
    line, first_result = result_line[0]
    process.stdout.close()
    process.stderr.close()
    if code:
        raise RuntimeError(f"{command} exited {code}: {error.strip()}")
    try:
        payload = json.loads(line)
    except json.JSONDecodeError as exc:
        raise RuntimeError(f"{command} produced invalid JSON: {line!r}; {error}") from exc
    return {
        "first_result_ms": (first_result - start) / 1_000_000,
        "process_wall_ms": (end - start) / 1_000_000,
        "result": payload,
        **({"stderr": error} if error else {}),
    }


def fingerprint(result: dict[str, Any]) -> list[tuple[Any, ...]]:
    return [
        (image["width"], image["height"], image["checksum"])
        for image in result.get("images", [])
    ]


def aggregate(runs: list[dict[str, Any]]) -> dict[str, Any]:
    result: dict[str, Any] = {
        "first_result_ms": summary([run["first_result_ms"] for run in runs]),
        "process_wall_ms": summary([run["process_wall_ms"] for run in runs]),
    }
    decode_runs = [run for run in runs if "total_ms" in run["result"]]
    if decode_runs:
        result["decode_total_ms"] = summary(
            [float(run["result"]["total_ms"]) for run in decode_runs]
        )
        megapixels = sum(
            image["width"] * image["height"] / 1_000_000
            for image in decode_runs[0]["result"]["images"]
        )
        result["megapixels"] = megapixels
        result["megapixels_per_second"] = summary(
            [megapixels * 1000 / float(run["result"]["total_ms"]) for run in decode_runs]
        )
        result["images_per_second"] = summary(
            [len(run["result"]["images"]) * 1000 / float(run["result"]["total_ms"])
             for run in decode_runs]
        )
        result["images"] = [
            {
                "path": image["path"],
                "width": image["width"],
                "height": image["height"],
                "checksum": image["checksum"],
                "decode_ms": summary([
                    float(run["result"]["images"][index]["decode_ms"])
                    for run in decode_runs
                ]),
                **({"checksum_ms": summary([
                    float(run["result"]["images"][index]["checksum_ms"])
                    for run in decode_runs
                ])} if all("checksum_ms" in run["result"]["images"][index]
                          for run in decode_runs) else {}),
            }
            for index, image in enumerate(decode_runs[0]["result"]["images"])
        ]
    return result


def render_report(report: dict[str, Any]) -> str:
    names = list(report["executables"])
    labels = {"cpp": "C++", "rust": "Rust", "python": "Python"}
    title = ", ".join(labels[name] for name in names)
    lines = [
        f"# {title} image loading comparison",
        "",
        f"Measured locally at {report['measured_at']} on {report['machine']['platform']}.",
        "",
        "All probes use the same Windows WIC decoder, the same pixel format, "
        "the same files and the same checksum workload. Each timed run starts a fresh process. "
        "Launch order rotates through permutations between rounds. One untimed warm-up precedes each "
        "case. Disk cache remains warm; this is not a cold-disk benchmark.",
        "",
        f"{report['rounds']} timed rounds per case; values below are medians "
        "with minimum–maximum ranges. Time to result includes process startup and JSON output. "
        "Internal decode time excludes process launch and exit.",
        "",
        "| Case | " + " | ".join(labels[name]+" time to result" for name in names) + " |",
        "| --- | " + " | ".join("---:" for _ in names) + " |",
    ]

    def milliseconds(values: dict[str, float]) -> str:
        return f"{values['median']:.1f} ms ({values['min']:.1f}–{values['max']:.1f})"

    for case in report["cases"]:
        lines.append(
            f"| {case['label']} | " + " | ".join(
                milliseconds(case["summary"][name]["first_result_ms"]) for name in names
            ) + " |"
        )
    batch = report["cases"][-1]
    lines.extend([
        "",
        "| Batch decode pipeline | " + " | ".join(labels[name] for name in names) + " |",
        "| --- | " + " | ".join("---:" for _ in names) + " |",
        "| Total | " + " | ".join(milliseconds(batch["summary"][name]["decode_total_ms"]) for name in names) + " |",
        "| Throughput | " + " | ".join(f"{batch['summary'][name]['megapixels_per_second']['median']:.1f} MP/s" for name in names) + " |",
        "",
        "| Batch image | Dimensions | " + " | ".join(labels[name]+" pipeline" for name in names) + " |",
        "| --- | --- | " + " | ".join("---:" for _ in names) + " |",
    ])
    for index, image in enumerate(batch["summary"][names[0]]["images"]):
        lines.append(
            f"| {Path(image['path']).name} | {image['width']} × {image['height']} | " +
            " | ".join(milliseconds(batch["summary"][name]["images"][index]["decode_ms"]) for name in names) + " |"
        )
    if "python" in names:
        checksum_total = statistics.median(
            sum(image.get("checksum_ms", 0) for image in run["result"]["images"])
            for run in batch["runs"]["python"]
        )
        lines.extend([
            "",
            f"Python's sampled checksum loop contributes {checksum_total:.1f} ms per batch "
            "(median), included above. The Python probe uses stdlib ctypes to call WIC; "
            "pixel decoding remains native. Interpreter/module startup and interpreted "
            "validation are part of its measured overhead. C++ and Rust are release builds. "
            "The Python interpreter is launched with -I to isolate user configuration; "
            "standard-library imports remain included.",
        ])
    lines.extend([
        "",
        "All corresponding dimensions and sampled pixel checksums matched. The probes decode "
        "and read pixels; they do not create a window, scale a preview, paint to a display, "
        "read photography metadata, animate GIFs, or develop RAW files. These figures compare "
        "language overhead around a shared native decoder and cannot establish the speed "
        "of a complete viewer or of different codec libraries.",
        "The startup case is a minimal command-line probe; it includes process launch and "
        "stdout/reader scheduling, and performs no GUI or decoder initialization. The batch "
        "pipeline includes COM/factory setup, memory allocation/initialization, full pixel "
        "decoding, sampled checksumming, and per-image teardown.",
        "",
        "## Reproduction",
        "",
        "```powershell",
        report["command"],
        "```",
        "",
        "Detailed individual measurements and file sizes are saved in the adjacent JSON report.",
        "",
    ])
    return "\n".join(lines)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--cpp", required=True, type=Path)
    parser.add_argument("--rust", required=True, type=Path)
    parser.add_argument("--python", type=Path, help="Add a CPython interpreter to the comparison")
    parser.add_argument("--python-script", type=Path, default=ROOT / "benchmarks/native_compare/python/main.py")
    parser.add_argument("--images", nargs="+", type=Path, default=list(DEFAULT_FIXTURES))
    parser.add_argument("--rounds", type=int, default=7)
    parser.add_argument("--batch-passes", type=int, default=1)
    parser.add_argument("--timeout", type=float, default=120)
    parser.add_argument("--out", type=Path, default=ROOT / "artifacts/native-comparison")
    args = parser.parse_args()
    if args.rounds < 3 or args.batch_passes < 1:
        parser.error("Use at least 3 rounds and 1 batch pass.")
    executables = {"cpp": args.cpp.resolve(), "rust": args.rust.resolve()}
    if args.python:
        executables = {"python": args.python.resolve(), **executables}
    commands = {name: [str(path)] for name, path in executables.items()}
    if args.python:
        commands["python"] += ["-I", str(args.python_script.resolve())]
    images = [path.resolve() for path in args.images]
    required = [*executables.values(), *images]
    if args.python: required.append(args.python_script.resolve())
    for path in required:
        if not path.is_file():
            parser.error(f"File does not exist: {path}")
    cases = [
        ("startup", "Startup to ready", ["--ready"]),
        ("first_image", "Startup + first 24 MP JPEG", ["--decode", str(images[0])]),
        ("largest_image", "Startup + 96 MP JPEG", ["--decode", str(images[min(2, len(images) - 1)])]),
        ("batch", f"Startup + {len(images) * args.batch_passes} large images",
         ["--decode", *[str(path) for path in images] * args.batch_passes]),
    ]
    report: dict[str, Any] = {
        "measured_at": dt.datetime.now(dt.timezone.utc).isoformat(),
        "machine": {"platform": platform.platform(), "machine": platform.machine(),
                    "processor": platform.processor(), "cpu_count": os.cpu_count()},
        "rounds": args.rounds,
        "batch_passes": args.batch_passes,
        "cache": "Warm OS file cache; one untimed warm-up per case and executable; no cache flushing.",
        "decoder": "Windows Imaging Component (WIC), same codec and pixel format in both probes",
        "files": [{"path": str(path), "bytes": path.stat().st_size} for path in images],
        "executables": {name: str(path) for name, path in executables.items()},
        "commands": commands,
        "buffer_initialization": "Both native probes and Python explicitly fill output memory with 0xA5",
        "command": subprocess.list2cmdline([sys.executable, *sys.argv]),
        "cases": [],
    }
    for case_index, (case_id, label, arguments) in enumerate(cases):
        print(f"{label}: warm-up", flush=True)
        warmup = {name: launch(command, arguments, args.timeout) for name, command in commands.items()}
        expected = fingerprint(warmup[next(iter(commands))]["result"])
        if any(fingerprint(run["result"]) != expected for run in warmup.values()):
            raise RuntimeError(f"Decoded pixel output differs between implementations: {case_id}")
        runs: dict[str, list[dict[str, Any]]] = {name: [] for name in executables}
        orders = []
        permutations = list(itertools.permutations(commands))
        for round_index in range(args.rounds):
            order = list(permutations[(round_index + case_index) % len(permutations)])
            orders.append(order)
            for name in order:
                run = launch(commands[name], arguments, args.timeout)
                if fingerprint(run["result"]) != expected:
                    raise RuntimeError(f"Decoded pixel output changed during benchmark: {name}, {case_id}")
                runs[name].append(run)
            print(f"  round {round_index + 1}/{args.rounds}", flush=True)
        report["cases"].append({
            "id": case_id, "label": label, "arguments": arguments,
            "execution_orders": orders, "warmup": warmup, "runs": runs,
            "summary": {name: aggregate(values) for name, values in runs.items()},
        })
    args.out.mkdir(parents=True, exist_ok=True)
    output_json = args.out / "results.json"
    output_markdown = args.out / "results.md"
    output_json.write_text(json.dumps(report, indent=2), encoding="utf-8")
    output_markdown.write_text(render_report(report), encoding="utf-8")
    print(f"Saved {output_json}\nSaved {output_markdown}", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
