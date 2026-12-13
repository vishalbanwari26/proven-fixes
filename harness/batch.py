"""Run a plan of agent runs, a few at a time, each in its own build slot.

  python harness/batch.py seed --slots 3
  python harness/batch.py eval --slots 3 --reps 4

Runs that already have a result.json are skipped, so a stopped batch can be resumed.
"""
import argparse
import os
import random
import subprocess
import sys
import threading
import queue

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
NOTES = {"C0": None, "C1": "notes/C1-from-memory.md", "C2": "notes/C2-proven.md", "C3": "notes/C3-ungated.md"}


def plan(phase, reps):
    jobs = []
    if phase == "seed":
        for rep in range(1, reps + 1):
            for task in ["button", "uart", "can"]:
                jobs.append(dict(task=task, condition="all-tools", rep=rep, notes=None, test_tool=True))
    else:
        for rep in range(1, reps + 1):
            for task in ["button-v", "uart-v", "can-v"]:
                for condition, notes in NOTES.items():
                    jobs.append(dict(task=task, condition=condition, rep=rep, notes=notes, test_tool=False))
        random.Random(7).shuffle(jobs)
    return jobs


def command(phase, job, slot):
    cmd = ["uv", "run", "-q", "--with", "httpx", "python", "-u", "-I", os.path.join(ROOT, "harness/agent_run.py"),
           "--task", job["task"], "--phase", phase, "--condition", job["condition"],
           "--rep", str(job["rep"]), "--slot", str(slot)]
    if job["notes"]:
        cmd += ["--notes", job["notes"]]
    if not job["test_tool"]:
        cmd.append("--no-test-tool")
    return cmd


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("phase", choices=["seed", "eval"])
    parser.add_argument("--slots", type=int, default=3)
    parser.add_argument("--reps", type=int, default=3)
    args = parser.parse_args()
    jobs = queue.Queue()
    for job in plan(args.phase, args.reps):
        jobs.put(job)
    log_dir = os.path.join(ROOT, "runs/logs", args.phase)
    os.makedirs(log_dir, exist_ok=True)
    lock = threading.Lock()

    def worker(slot):
        while True:
            if os.path.exists(os.path.join(ROOT, "runs", "LIMIT_HIT")):
                return
            try:
                job = jobs.get_nowait()
            except queue.Empty:
                return
            name = f"{job['task']}__{job['condition']}__r{job['rep']}"
            with open(os.path.join(log_dir, f"{name}.log"), "w") as log:
                subprocess.run(command(args.phase, job, slot), cwd=ROOT, stdout=log,
                               stderr=subprocess.STDOUT, stdin=subprocess.DEVNULL)
            tail = open(os.path.join(log_dir, f"{name}.log")).read().strip().splitlines()[-1:]
            with lock:
                print(f"[slot {slot}] {name}: {tail[0][:300] if tail else 'no output'}", flush=True)

    threads = [threading.Thread(target=worker, args=(slot,)) for slot in range(args.slots)]
    for thread in threads:
        thread.start()
    for thread in threads:
        thread.join()
    print("batch done", flush=True)


if __name__ == "__main__":
    main()
