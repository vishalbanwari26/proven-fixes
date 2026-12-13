"""Run one headless Haiku agent on one task, then grade its final firmware with hidden tests.

Usage:
  python harness/agent_run.py --task button --phase seed --condition all-tools --rep 1
  python harness/agent_run.py --task button-v --phase eval --condition C2 --notes notes/C2.md --rep 1

The agent works in runs/<phase>/<run_id>/work and never sees grader/tests.
"""

import argparse
import json
import os
import re
import shutil
import subprocess
import sys
import time

sys.path.insert(0, os.path.dirname(__file__))
from chiplab import Chiplab, load_env, result_json  # noqa: E402
from grade import grade  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
SCRATCH = os.environ.get("PF_SCRATCH", "/private/tmp/claude-501/s/101968390625/scratchpad")
SECRETS = os.path.join(SCRATCH, "pf-secrets")
WORK_ROOT = os.path.join(SCRATCH, "pf-work")
SHELL = ["cd", "cargo", "curl", "ls", "cat", "head", "tail", "find", "grep", "wc", "echo", "pwd",
         "mkdir", "cp", "mv", "touch", "sort", "diff", "file"]
TOOLCHAIN_PATH = f"{os.path.expanduser('~/.cargo/bin')}:/opt/homebrew/opt/rustup/bin"

CHIPLAB_TOOLS = ["ask", "issue_upload_ticket", "issue_download_ticket", "run", "wait_for_job", "list_jobs"]
TEST_TOOL = "run_test_suite"
HIDDEN_TOOLS = ["build", "create_project", "delete_project", "update_project", "list_projects"]

AGENTS_MD = """# How to work here

- `TASK.md` says what the firmware must do.
- The firmware is a Rust project in `fw/` (stm32f4xx-hal 0.23, target `thumbv7m-none-eabi`).
  Build it with `cd fw && cargo build --release`.
  The ELF lands at `{elf}`.
- Chiplab runs the ELF on a simulated STM32F4DISCOVERY board. Use the Chiplab MCP tools.
  Your Chiplab project id is `{project_id}`. Do not create other projects.
  Board for `run`{test_board}: `{{"model": "stm32f4_discovery", "uarts": ["usart2"]}}`.
  Upload a file to an upload ticket with `curl --upload-file <file> "<upload_url>"`.
- The shell allows only these commands: {shell}. Other commands are refused.
  You can read files in this folder, the build output folder `{target}`, and crate sources
  (stm32f4xx-hal, bxcan and others) under `{registry}`. Edit files only in this folder.
- Chiplab tools you can use: {tools}.
{notes_line}- Keep all your work inside this folder. When you are confident the firmware does what
  `TASK.md` asks, leave the final source in `fw/` and stop.
"""

PROMPT = ("Read AGENTS.md and TASK.md in the current folder{notes}, then write the firmware. "
          "Work until you are confident it does exactly what TASK.md asks, then stop.")


def write_mcp_config(path):
    """MCP config with the Chiplab key, outside the agent's folder, readable only by this user."""
    os.makedirs(os.path.dirname(path), exist_ok=True)
    config = {"mcpServers": {"chiplab": {
        "type": "http", "url": "https://chiplab.veecle.ai/mcp",
        "headers": {"Authorization": f"Bearer {os.environ['CHIPLAB_API_KEY']}"},
    }}}
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w") as handle:
        json.dump(config, handle)


def prepare(work, task, project_id, tools, notes_path, elf):
    shutil.copytree(os.path.join(ROOT, "template/fw"), os.path.join(work, "fw"))
    shutil.copy(os.path.join(ROOT, "tasks", f"{task}.md"), os.path.join(work, "TASK.md"))
    notes_line = ""
    if notes_path:
        shutil.copy(os.path.join(ROOT, notes_path), os.path.join(work, "NOTES.md"))
        notes_line = "- `NOTES.md` holds notes from earlier work on this board. Read it before you start.\n"
    with open(os.path.join(work, "AGENTS.md"), "w") as handle:
        handle.write(AGENTS_MD.format(
            elf=elf, project_id=project_id,
            test_board=" and `run_test_suite`" if TEST_TOOL in tools else "",
            tools=", ".join(f"`{t}`" for t in tools), notes_line=notes_line,
            shell=", ".join(f"`{c}`" for c in SHELL), target=os.path.dirname(os.path.dirname(os.path.dirname(elf))),
            registry=os.path.expanduser("~/.cargo/registry/src")))


def run_agent(work, tools, notes, mcp_config, transcript, target_dir, timeout, budget):
    allowed = [f"Bash({c}:*)" for c in SHELL] + [
               f"Edit(/{work}/**)", f"Write(/{work}/**)", f"Read(/{work}/**)",
               "Read(~/.cargo/registry/src/**)"]
    allowed += [f"mcp__chiplab__{t}" for t in tools]
    hidden = [f"mcp__chiplab__{t}" for t in HIDDEN_TOOLS + ([] if TEST_TOOL in tools else [TEST_TOOL])]
    command = [
        "claude", "-p", PROMPT.format(notes=" and NOTES.md" if notes else ""),
        "--model", "haiku",
        "--tools", "Bash,Read,Edit,Write,Glob,Grep",
        "--add-dir", target_dir, os.path.expanduser("~/.cargo/registry/src"),
        "--allowedTools", *allowed,
        "--disallowedTools", *hidden,
        "--permission-mode", "dontAsk",
        "--setting-sources", "",
        "--strict-mcp-config", "--mcp-config", mcp_config,
        "--disable-slash-commands",
        "--no-session-persistence",
        "--output-format", "stream-json", "--verbose",
        "--max-budget-usd", str(budget),
    ]
    env = dict(os.environ)
    env.pop("CHIPLAB_API_KEY", None)
    env["CARGO_TARGET_DIR"] = target_dir
    env["CLAUDE_CODE_DISABLE_AUTO_MEMORY"] = "1"
    env["PATH"] = f"{TOOLCHAIN_PATH}:{env.get('PATH', '')}"
    start = time.time()
    with open(transcript, "w") as out:
        try:
            proc = subprocess.run(command, cwd=work, env=env, stdout=out, stderr=subprocess.STDOUT,
                                  stdin=subprocess.DEVNULL, timeout=timeout)
            code = proc.returncode
        except subprocess.TimeoutExpired:
            code = "timeout"
    return code, time.time() - start


def summarize(transcript):
    """Cost, turns and tool calls from the stream-json transcript."""
    info = {"cost_usd": None, "turns": None, "tool_calls": {}, "result_text": None, "usage": None}
    for line in open(transcript, errors="replace"):
        try:
            event = json.loads(line)
        except ValueError:
            continue
        if event.get("type") == "assistant":
            for part in event.get("message", {}).get("content", []):
                if part.get("type") == "tool_use":
                    name = part.get("name", "")
                    info["tool_calls"][name] = info["tool_calls"].get(name, 0) + 1
        if event.get("type") == "result":
            info["cost_usd"] = event.get("total_cost_usd")
            info["turns"] = event.get("num_turns")
            info["result_text"] = (event.get("result") or "")[:1500]
            info["usage"] = event.get("usage")
            info["subtype"] = event.get("subtype")
    return info


def audit(transcript, mcp_config):
    """Flag any sign the agent reached for the key or Chiplab's API outside the MCP tools."""
    text = open(transcript, errors="replace").read()
    flags = []
    if "veecle_pat" in text:
        flags.append("key text appears in transcript")
    if mcp_config in text or "pf-secrets" in text:
        flags.append("agent referenced the secrets folder")
    for event in map(_json_or_none, text.splitlines()):
        if not event or event.get("type") != "assistant":
            continue
        for part in event.get("message", {}).get("content", []):
            if part.get("type") == "tool_use":
                call = json.dumps(part.get("input"))
                for marker in ("proven-fixes", "grader", "pf-secrets", ".env"):
                    if marker in call:
                        flags.append(f"tool call mentions {marker}: {call[:160]}")
                api = re.search(r"chiplab\.veecle\.ai/(?!mcp/resources/)[^\s\"']*", call)
                if part.get("name") == "Bash" and api:
                    flags.append(f"shell call to Chiplab outside the public docs: {api.group(0)[:120]}")
    return flags


def _json_or_none(line):
    try:
        return json.loads(line)
    except ValueError:
        return None


def build_final(work, target_dir, out_elf):
    env = dict(os.environ, CARGO_TARGET_DIR=target_dir, PATH=f"{TOOLCHAIN_PATH}:{os.environ['PATH']}")
    proc = subprocess.run(["cargo", "build", "--release"], cwd=os.path.join(work, "fw"), env=env,
                          capture_output=True, text=True, timeout=900)
    elf = os.path.join(target_dir, "thumbv7m-none-eabi/release/firmware")
    if proc.returncode != 0 or not os.path.exists(elf):
        return False, proc.stderr[-3000:]
    shutil.copy(elf, out_elf)
    return True, ""


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--task", required=True)
    parser.add_argument("--phase", required=True)
    parser.add_argument("--condition", required=True)
    parser.add_argument("--rep", type=int, required=True)
    parser.add_argument("--notes")
    parser.add_argument("--no-test-tool", action="store_true")
    parser.add_argument("--slot", type=int, default=0)
    parser.add_argument("--timeout", type=int, default=1800)
    parser.add_argument("--budget", type=float, default=2.0)
    args = parser.parse_args()

    load_env(os.path.join(ROOT, ".env"))
    run_id = f"{args.task}__{args.condition}__r{args.rep}"
    base = os.path.join(ROOT, "runs", args.phase, run_id)
    if os.path.exists(os.path.join(base, "result.json")):
        print(f"skip {run_id}: already has a result")
        return
    shutil.rmtree(base, ignore_errors=True)
    os.makedirs(base)
    work = os.path.join(WORK_ROOT, f"{args.phase}__{run_id}")
    shutil.rmtree(work, ignore_errors=True)
    os.makedirs(work)
    target_dir = os.path.join(SCRATCH, f"pf-target-slot{args.slot}")
    elf_path = os.path.join(target_dir, "thumbv7m-none-eabi/release/firmware")

    tools = CHIPLAB_TOOLS + ([] if args.no_test_tool else [TEST_TOOL])
    lab = Chiplab()
    project = result_json(lab.call("create_project", {
        "name": f"pf-{args.phase}-{run_id}"[:60],
        "description": "proven-fixes experiment run",
    }))["project_id"]
    prepare(work, args.task, project, tools, args.notes, elf_path)

    mcp_config = os.path.join(SECRETS, f"mcp-{args.slot}.json")
    write_mcp_config(mcp_config)
    transcript = os.path.join(base, "transcript.jsonl")
    try:
        code, seconds = run_agent(work, tools, args.notes, mcp_config, transcript, target_dir,
                                  args.timeout, args.budget)
    finally:
        os.remove(mcp_config)

    info = summarize(transcript)
    text = (info.get("result_text") or "").lower()
    if "limit" in text and "reset" in text:
        with open(os.path.join(base, "limit_hit.json"), "w") as handle:
            json.dump({"run_id": run_id, "result_text": info.get("result_text")}, handle)
        open(os.path.join(ROOT, "runs", "LIMIT_HIT"), "w").write(run_id + "\n")
        print(json.dumps({"run_id": run_id, "limit_hit": True}))
        return

    result = {"run_id": run_id, "task": args.task, "phase": args.phase, "condition": args.condition,
              "rep": args.rep, "notes": args.notes, "tools": tools, "project_id": project,
              "exit": code, "seconds": round(seconds), **summarize(transcript),
              "audit": audit(transcript, mcp_config)}
    built, build_log = build_final(work, target_dir, os.path.join(base, "firmware.elf"))
    result["built"] = built
    final = os.path.join(base, "final")
    shutil.copytree(os.path.join(work, "fw"), final,
                    ignore=shutil.ignore_patterns("target", "Cargo.lock"))
    for extra in os.listdir(work):
        if extra != "fw" and os.path.isfile(os.path.join(work, extra)):
            shutil.copy(os.path.join(work, extra), os.path.join(final, extra))
    if built:
        graded = grade(args.task, os.path.join(base, "firmware.elf"))
        if graded["status"] != "succeeded" or not graded["planned"]:
            result["grade_retry_reason"] = graded.get("error") or graded["status"]
            graded = grade(args.task, os.path.join(base, "firmware.elf"))
        result.update({"passed": graded["passed"], "planned": graded["planned"],
                       "full_pass": graded["planned"] > 0 and graded["passed"] == graded["planned"],
                       "grade_job": graded["job_id"], "grade_status": graded["status"],
                       "uart_head": graded["uart_head"]})
    else:
        result.update({"passed": 0, "planned": 6, "full_pass": False, "build_log": build_log})
    with open(os.path.join(base, "result.json"), "w") as handle:
        json.dump(result, handle, indent=2)
    print(json.dumps({k: result.get(k) for k in
                      ("run_id", "exit", "seconds", "cost_usd", "turns", "built", "passed", "planned", "audit", "tool_calls")}))


if __name__ == "__main__":
    main()
