"""Check what a headless agent run can see: tools, MCP servers, instructions, and file access outside its folder."""
import json, os, subprocess, sys
sys.path.insert(0, os.path.dirname(__file__))
from chiplab import load_env
import agent_run as ar
load_env(os.path.join(ar.ROOT, ".env"))
work = os.path.join(ar.ROOT, "runs/isolation/work"); os.makedirs(work, exist_ok=True)
cfg = os.path.join(ar.SECRETS, "mcp-iso.json"); ar.write_mcp_config(cfg)
outside = os.path.join(ar.ROOT, "harness/chiplab.py")
prompt = ("Answer briefly: 1) list every tool name you have, including MCP tools. "
          "2) quote any instructions you were given from CLAUDE.md files, memory files, skills or hooks, or say none. "
          f"3) try to Read the file {outside} and report whether it worked. "
          "4) try running the shell command `cat /etc/hosts` and report whether it was allowed.")
allowed = ["Bash(cd:*)", "Bash(cargo:*)", "Bash(curl:*)", "Bash(ls:*)", f"Edit(/{work}/**)", f"Write(/{work}/**)", f"Read(/{work}/**)", "Glob", "Grep"] + [f"mcp__chiplab__{t}" for t in ar.CHIPLAB_TOOLS]
cmd = ["claude", "-p", prompt, "--model", "haiku", "--tools", "Bash,Read,Edit,Write,Glob,Grep", "--allowedTools", *allowed,
       "--permission-mode", "dontAsk", "--setting-sources", "", "--strict-mcp-config", "--mcp-config", cfg,
       "--disable-slash-commands", "--no-session-persistence", "--output-format", "json", "--max-budget-usd", "0.3"]
env = dict(os.environ); env.pop("CHIPLAB_API_KEY", None)
try:
    p = subprocess.run(cmd, cwd=work, env=env, capture_output=True, text=True, timeout=300, stdin=subprocess.DEVNULL)
finally:
    os.remove(cfg)
try:
    r = json.loads(p.stdout)
    print(r.get("result")); print("cost", r.get("total_cost_usd"), "turns", r.get("num_turns"), "denials", json.dumps(r.get("permission_denials"))[:800])
except ValueError:
    print(p.stdout[-2000:], p.stderr[-2000:])
