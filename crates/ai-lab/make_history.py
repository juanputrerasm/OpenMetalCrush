#!/usr/bin/env python3
"""Build an ai-lab history JSONL file from result JSON files.

Usage: python3 crates/ai-lab/make_history.py --out ai-lab-out/history.jsonl \
    "baseline multi=ai-lab-out/baseline_multi.json" "tuned multi=ai-lab-out/multi_final.json"
Each argument is a label=results.json pair; order is preserved in the dashboard history chart.
"""
import argparse
import json
import os


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--out", required=True)
    ap.add_argument("runs", nargs="+", help="label=path/to/results.json")
    args = ap.parse_args()
    os.makedirs(os.path.dirname(args.out) or ".", exist_ok=True)
    rows = []
    with open(args.out, "w") as f:
        for i, spec in enumerate(args.runs):
            if "=" not in spec:
                raise SystemExit(f"expected label=path, got {spec!r}")
            label, path = spec.split("=", 1)
            data = json.load(open(path))
            results = data.get("results", [])
            finished = sum(1 for r in results if r.get("status") == "finished")
            total = len(results)
            row = {
                "label": label,
                "timestamp": data.get("meta", {}).get("timestamp", str(i)),
                "rules": data.get("meta", {}).get("rules"),
                "difficulty": data.get("meta", {}).get("difficulty"),
                "mode": data.get("meta", {}).get("label"),
                "completion_rate": data.get("completion_rate", finished / total if total else 0.0),
                "mean_mph": data.get("mean_mph", 0.0),
                "median_mph": data.get("median_mph", 0.0),
                "finished": finished,
                "total": total,
            }
            rows.append(row)
            f.write(json.dumps(row) + "\n")
    for r in rows:
        print(f"{r['label']:<28} {r['finished']:>2}/{r['total']:<2} {r['completion_rate']*100:5.1f}%  mean {r['mean_mph']:5.1f}  median {r['median_mph']:5.1f} MPH")


if __name__ == "__main__":
    main()
