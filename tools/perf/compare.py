#!/usr/bin/env python3
"""Summarize a run or compare multiple log names against the first."""
import csv
import json
import math
import re
import statistics
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2] / ".cache/typing-perf/logs"
MIB = 1 << 20


def stats(samples):
    data = sorted(x for x in samples if x is not None)
    n = len(data)
    if not n:
        return {}
    return dict(n=n, mean=statistics.mean(data), p50=statistics.median(data),
                p95=data[math.ceil(n * 0.95) - 1], peak=data[-1])


def report(tag):
    path = ROOT / tag
    events = [json.loads(s) for s in (path / "events.jsonl").read_text().splitlines()]
    cfg = events[0]
    cfg["MallocLargeCache"] = (path / "MallocLargeCache").read_text().strip()
    rows = [r for r in events if r["event"] == "case" and r["round"] > 0]
    if events[-1]["event"] != "end" or len(rows) != cfg["rounds"] * cfg["cases"]:
        raise SystemExit(f"{tag} 未跑完")
    if events[1]["timeout"]:
        raise SystemExit(f"{tag} 预热超时")
    with (path / "memory.csv").open() as file:
        # A child exiting between waitpid and proc_pid_rusage can report zero.
        mem = [(int(t), int(v), int(p)) for t, v, p in list(csv.reader(file))[1:]
               if int(v) and int(t) <= events[-1]["epoch_us"]]
    active = [v for t, v, _ in mem if rows[0]["start_us"] <= t <= rows[-1]["end_us"]]
    if not active:
        raise SystemExit(f"{tag} 缺少打字期间内存样本")
    good = [r for r in rows if not r["timeout"]]
    metrics = {
        "physical_MiB": stats(v / MIB for v in active),
        "sync_ms": stats(ms for r in rows for ms in r["sync_ms"]),
        "tail_ms": stats(max(0, r["final_ms"] - r["sync_ms"][-1]) for r in good),
        **{k: stats(r[k] for r in rows) for k in ("final_ms", "ane_ms", "gpu_ms", "commit_ms")},
    }
    summary = dict(config=cfg, metrics=metrics, cold_ms=events[2]["cold_ms"],
                   peak_mib=max(p for _, _, p in mem) / MIB, last_mib=mem[-1][1] / MIB,
                   over_500mb=sum(v > 500_000_000 for v in active) / len(active),
                   top1=sum(r["rank"] == 1 for r in good), top5=sum(bool(r["rank"]) for r in good),
                   total=len(rows), timeouts=len(rows) - len(good), dual=sum(all(r["request"]) for r in rows))
    (path / "summary.json").write_text(json.dumps(summary, indent=2) + "\n")
    print(tag, cfg["version"], cfg["workload"], cfg["rounds"], "轮", cfg["step_ms"], "ms/键",
          "MallocLargeCache=" + cfg["MallocLargeCache"])
    print("首选 {top1}/{total}  前五 {top5}/{total}  超时 {timeouts}  双路 {dual}".format(**summary))
    print("预热 {cold_ms:.1f} ms  含启动峰值 {peak_mib:.1f} MiB  末次 {last_mib:.1f} MiB  "
          "打字时超过 500 MB 的采样占 {over_500mb:.1%}".format(**summary))
    for key, values in metrics.items():
        if values:
            print(f"{key:14}", "n={n}  mean={mean:.3f}  p50={p50:.3f}  p95={p95:.3f}  max={peak:.3f}".format(**values))
    for r in rows:
        if r["timeout"] or r["rank"] != 1:
            print("请核对", r["round"], r["index"], r["keys"], r["gold"], r["items"], r["pending"])
    return summary, rows


def compare(base, old, tag, new):
    a, left = old
    b, right = new
    for key in ("step_ms", "workload", "rounds", "idle_ms", "cases"):
        if a["config"][key] != b["config"][key]:
            raise SystemExit(f"{key} 不同，无法配对")
    if (ROOT / base / "resources.sha256").read_bytes() != (ROOT / tag / "resources.sha256").read_bytes():
        raise SystemExit("词典或模型不同，无法配对")
    with (ROOT / tag / f"changes-vs-{base}.tsv").open("w", newline="") as file:
        writer = csv.writer(file, delimiter="\t")
        writer.writerow(("round", "index", "keys", "field", "base", "new"))
        for x, y in zip(left, right):
            if any(x[k] != y[k] for k in ("round", "index", "keys", "gold")):
                raise SystemExit("用例不同，无法配对")
            for key in ("left", "request", "items", "commit", "timeout"):
                if x[key] != y[key]:
                    writer.writerow((x["round"], x["index"], x["keys"], key, x[key], y[key]))
    print(base, "→", tag)
    for k in (1, 5):
        print(f"前 {k} 项变化", sum(x["items"][:k] != y["items"][:k] for x, y in zip(left, right)), "组")
    if a["timeouts"] or b["timeouts"]:
        print("有超时，最终延迟仅统计已完成的候选")
    for key, before in a["metrics"].items():
        after = b["metrics"][key]
        if before and after:
            print(f"{key:14}", "  ".join(f"{k} {before[k]:.3f} → {after[k]:.3f}" for k in ("p50", "p95", "peak")))


if __name__ == "__main__":
    tags = sys.argv[1:]
    if not tags or not all(re.fullmatch(r"[A-Za-z0-9_-]+", tag) for tag in tags):
        raise SystemExit("compare.py LOG_TAG [LOG_TAG ...]")
    reference = report(tags[0])
    for name in tags[1:]:
        compare(tags[0], reference, name, report(name))
