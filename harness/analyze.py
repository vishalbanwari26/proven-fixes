"""Summarize a phase: full-pass rate per condition with 95% Wilson intervals, tests passed, cost.

  python harness/analyze.py eval
"""
import glob
import json
import math
import os
import sys
from collections import defaultdict

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))


def wilson(k, n, z=1.96):
    if n == 0:
        return (0.0, 0.0)
    p = k / n
    centre = (p + z * z / (2 * n)) / (1 + z * z / n)
    half = z * math.sqrt(p * (1 - p) / n + z * z / (4 * n * n)) / (1 + z * z / n)
    return (max(0.0, centre - half), min(1.0, centre + half))


def load(phase):
    rows = []
    for path in glob.glob(os.path.join(ROOT, "runs", phase, "*", "result.json")):
        rows.append(json.load(open(path)))
    return rows


def chiplab_calls(row, name):
    return row.get("tool_calls", {}).get(f"mcp__chiplab__{name}", 0)


def table(rows, key):
    groups = defaultdict(list)
    for row in rows:
        groups[key(row)].append(row)
    out = []
    for name in sorted(groups):
        group = groups[name]
        k = sum(1 for r in group if r.get("full_pass"))
        n = len(group)
        lo, hi = wilson(k, n)
        tests = sum(r.get("passed", 0) for r in group) / max(1, sum(r.get("planned", 6) for r in group))
        cost = [r["cost_usd"] for r in group if r.get("cost_usd") is not None]
        out.append({
            "group": name, "full_pass": k, "runs": n, "rate": k / n if n else 0, "ci95": [lo, hi],
            "tests_passed_share": tests,
            "mean_cost_usd": sum(cost) / len(cost) if cost else None,
            "mean_turns": sum(r.get("turns") or 0 for r in group) / n,
            "mean_runs_on_chiplab": sum(chiplab_calls(r, "run") for r in group) / n,
            "mean_test_suites": sum(chiplab_calls(r, "run_test_suite") for r in group) / n,
            "mean_seconds": sum(r.get("seconds") or 0 for r in group) / n,
            "audit_flags": sum(len(r.get("audit") or []) for r in group),
            "build_failures": sum(1 for r in group if not r.get("built")),
        })
    return out


def markdown(title, stats):
    lines = [f"### {title}", "", "| group | full pass | 95% CI | tests passed | mean cost | mean turns | chiplab runs | test suites | build fails |",
             "|---|---|---|---|---|---|---|---|---|"]
    for s in stats:
        cost = f"${s['mean_cost_usd']:.3f}" if s["mean_cost_usd"] is not None else "n/a"
        lines.append(f"| {s['group']} | {s['full_pass']}/{s['runs']} | {s['ci95'][0]:.0%} to {s['ci95'][1]:.0%} | "
                     f"{s['tests_passed_share']:.0%} | {cost} | {s['mean_turns']:.1f} | {s['mean_runs_on_chiplab']:.1f} | "
                     f"{s['mean_test_suites']:.1f} | {s['build_failures']} |")
    return "\n".join(lines) + "\n"


def main():
    phase = sys.argv[1]
    rows = load(phase)
    by_condition = table(rows, lambda r: r["condition"])
    by_cell = table(rows, lambda r: f"{r['task']} / {r['condition']}")
    report = {"phase": phase, "runs": len(rows), "by_condition": by_condition, "by_task_condition": by_cell,
              "total_cost_usd": sum(r.get("cost_usd") or 0 for r in rows),
              "audit": [f for r in rows for f in (r.get("audit") or [])]}
    os.makedirs(os.path.join(ROOT, "results"), exist_ok=True)
    json.dump(report, open(os.path.join(ROOT, "results", f"{phase}.json"), "w"), indent=2)
    text = markdown(f"{phase}: by condition", by_condition) + "\n" + markdown(f"{phase}: by task and condition", by_cell)
    text += f"\nTotal agent cost: ${report['total_cost_usd']:.2f} over {len(rows)} runs. Audit flags: {len(report['audit'])}.\n"
    open(os.path.join(ROOT, "results", f"{phase}.md"), "w").write(text)
    print(text)


if __name__ == "__main__":
    main()
