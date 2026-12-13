"""Turn seed runs into notes for later agents.

C2 (proven): lessons only from runs whose final firmware passed every hidden test.
C3 (ungated): lessons from every seed run, whatever happened.
Same extractor, same merger, same length cap. The only difference is the gate.

Usage: python harness/distill.py runs/seed
"""

import glob
import json
import os
import subprocess
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
WORDS = 450


def haiku(prompt, budget=0.5):
    prompt = prompt.replace("\x00", "")
    command = ["claude", "-p", prompt, "--model", "haiku", "--tools", "", "--setting-sources", "",
               "--strict-mcp-config", "--disable-slash-commands", "--no-session-persistence",
               "--output-format", "json", "--max-budget-usd", str(budget)]
    env = dict(os.environ, CLAUDE_CODE_DISABLE_AUTO_MEMORY="1")
    work = os.path.join(ROOT, "runs/notes-gen")
    os.makedirs(work, exist_ok=True)
    proc = subprocess.run(command, cwd=work, env=env, capture_output=True, text=True,
                          timeout=600, stdin=subprocess.DEVNULL)
    result = json.loads(proc.stdout)
    return result["result"].strip(), result.get("total_cost_usd") or 0


def condense(transcript, limit=45000):
    """The agent's work as a readable log: its words, its tool calls, and what came back."""
    lines = []
    for raw in open(transcript, errors="replace"):
        try:
            event = json.loads(raw)
        except ValueError:
            continue
        kind = event.get("type")
        content = event.get("message", {}).get("content", []) if kind in ("assistant", "user") else []
        if isinstance(content, str):
            content = [{"type": "text", "text": content}]
        for part in content:
            if part.get("type") == "text" and kind == "assistant":
                lines.append(f"AGENT: {part['text'][:800]}")
            elif part.get("type") == "tool_use":
                lines.append(f"CALL {part['name'].replace('mcp__chiplab__', 'chiplab.')}: "
                             f"{json.dumps(part['input'])[:700]}")
            elif part.get("type") == "tool_result":
                body = part.get("content")
                if isinstance(body, list):
                    body = " ".join(b.get("text", "") for b in body if isinstance(b, dict))
                lines.append(f"RESULT: {str(body)[:900]}")
    text = "\n".join(lines)
    if len(text) > limit:
        text = text[: limit // 3] + "\n[...]\n" + text[-2 * limit // 3:]
    return text


EXTRACT = """Below is the work log of an AI agent that wrote Rust firmware (stm32f4xx-hal 0.23) for the
STM32F4DISCOVERY board and ran it on Chiplab, a hosted simulator of the board.

The task it was given:
{task}

Its work log:
{log}

List the lessons from this log that would help another agent on similar tasks on this board and
simulator: each problem the agent ran into and the change that fixed it, or a fact it learned
about the board, the HAL or the simulator. Only lessons this log shows. Output a JSON array only:
[{{"lesson": "...", "evidence": "what in the log shows it"}}]"""

MERGE = """Below are lessons other AI agents recorded while writing Rust firmware (stm32f4xx-hal 0.23)
for the STM32F4DISCOVERY board on Chiplab, a hosted simulator of the board.
Each lesson names the run it came from.

{lessons}

Write NOTES.md for future agents doing similar tasks on this board: merge duplicates, keep the
concrete details (APIs, init order, what to check), and after each point name the runs it came
from in brackets, e.g. [button-r1, can-r2]. At most {words} words. Output only the markdown."""


def lessons_for(run_dir):
    result = json.load(open(os.path.join(run_dir, "result.json")))
    task = open(os.path.join(ROOT, "tasks", f"{result['task']}.md")).read()
    log = condense(os.path.join(run_dir, "transcript.jsonl"))
    text, cost = haiku(EXTRACT.format(task=task, log=log))
    start, end = text.find("["), text.rfind("]")
    try:
        lessons = json.loads(text[start:end + 1])
    except ValueError:
        lessons = [{"lesson": text[:1500], "evidence": "unparsed"}]
    short = f"{result['task']}-r{result['rep']}"
    return {"run": short, "full_pass": result.get("full_pass", False),
            "passed": result.get("passed"), "planned": result.get("planned"),
            "lessons": lessons}, cost


def merge(entries):
    blocks = []
    for entry in entries:
        for lesson in entry["lessons"]:
            blocks.append(f"- ({entry['run']}) {lesson.get('lesson', '')}")
    text, cost = haiku(MERGE.format(lessons="\n".join(blocks), words=WORDS))
    return text, cost


def main():
    seed = sys.argv[1]
    cache = os.path.join(seed, "lessons.json")
    entries, total = [], 0.0
    if os.path.exists(cache):
        entries = json.load(open(cache))
    done = {e["run"] for e in entries}
    for run_dir in sorted(glob.glob(os.path.join(seed, "*"))):
        if not os.path.exists(os.path.join(run_dir, "result.json")):
            continue
        result = json.load(open(os.path.join(run_dir, "result.json")))
        if f"{result['task']}-r{result['rep']}" in done:
            continue
        entry, cost = lessons_for(run_dir)
        entries.append(entry)
        total += cost
        json.dump(entries, open(cache, "w"), indent=2)
        print(f"{entry['run']}: {len(entry['lessons'])} lessons, full_pass={entry['full_pass']}")

    proven = [e for e in entries if e["full_pass"]]
    header_c2 = ("<!-- C2 proven: lessons only from seed runs whose final firmware passed every "
                 f"hidden test ({len(proven)} of {len(entries)} runs) -->\n")
    header_c3 = f"<!-- C3 ungated: lessons from all {len(entries)} seed runs -->\n"
    c2, cost2 = merge(proven)
    c3, cost3 = merge(entries)
    open(os.path.join(ROOT, "notes/C2-proven.md"), "w").write(header_c2 + c2 + "\n")
    open(os.path.join(ROOT, "notes/C3-ungated.md"), "w").write(header_c3 + c3 + "\n")
    total += cost2 + cost3
    print(f"C2 from {len(proven)} runs, C3 from {len(entries)} runs, distill cost ${total:.3f}")


if __name__ == "__main__":
    main()
