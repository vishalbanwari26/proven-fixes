"""C1: notes Haiku writes from memory, with no runs behind them (the SkillsBench-style baseline)."""
import json, os, subprocess
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
tasks = "\n\n".join(open(os.path.join(ROOT, "tasks", f"{t}.md")).read() for t in ["button", "uart", "can"])
prompt = f"""Other AI agents will write Rust firmware (stm32f4xx-hal 0.23, no_std, target thumbv7m-none-eabi)
for the STM32F4DISCOVERY board and test it on Chiplab, a hosted simulator of the board.
They will get tasks like these three:

{tasks}

Write NOTES.md for those agents: the practical tips, pitfalls and fixes that will help them get tasks
like these right on the first try. Be concrete (APIs, registers, init order, what to check).
At most 450 words. Output only the markdown."""
cmd = ["claude", "-p", prompt, "--model", "haiku", "--tools", "", "--setting-sources", "", "--strict-mcp-config",
       "--disable-slash-commands", "--no-session-persistence", "--output-format", "json", "--max-budget-usd", "0.3"]
env = dict(os.environ, CLAUDE_CODE_DISABLE_AUTO_MEMORY="1")
work = os.path.join(ROOT, "runs/notes-gen"); os.makedirs(work, exist_ok=True)
p = subprocess.run(cmd, cwd=work, env=env, capture_output=True, text=True, timeout=300, stdin=subprocess.DEVNULL)
r = json.loads(p.stdout)
open(os.path.join(ROOT, "notes/C1-from-memory.md"), "w").write(r["result"].strip() + "\n")
json.dump({"cost_usd": r.get("total_cost_usd"), "prompt": prompt}, open(os.path.join(work, "c1_meta.json"), "w"), indent=2)
print("cost", r.get("total_cost_usd"), "words", len(r["result"].split()))
