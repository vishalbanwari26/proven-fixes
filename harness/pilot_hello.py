"""One plain run and one test-suite run of Chiplab's hello example, to see what each costs."""
import json, os, sys
sys.path.insert(0, os.path.dirname(__file__))
from chiplab import Chiplab, load_env, result_json, upload, wait
import httpx
load_env(); lab = Chiplab()
projects = result_json(lab.call("list_projects"))
print("projects:", json.dumps(projects)[:300])
found = [p for p in projects.get("projects", []) if p.get("name") == "proven-fixes-grader"]
pid = found[0]["project_id"] if found else result_json(lab.call("create_project", {"name": "proven-fixes-grader", "description": "Hidden-test grader for the proven-fixes experiment"}))["project_id"]
print("project", pid)
elf = "target/thumbv7m-none-eabi/release/hello-stm32f4-discovery"
art = upload(lab, pid, elf)
board = {"model": "stm32f4_discovery", "uarts": ["usart2"]}
started = lab.call("run", {"project_id": pid, "artifact_id": art, "board": board})
print("run:", json.dumps(result_json(started))[:400])
run_id = result_json(started)["run_id"]
state = wait(lab, run_id)
print("run state:", json.dumps(state)[:800])
open("runs/probe/hello.test.ts", "w").write('import { expect } from "jsr:@std/expect";\nDeno.test("greets", async () => {\n  const o = await simulation.runUntilUartLine("Hello world!", 5000);\n  expect(o.kind).toBe("matched");\n});\n')
suite = upload(lab, pid, "runs/probe/hello.test.ts")
fw = upload(lab, pid, elf)
started = lab.call("run_test_suite", {"project_id": pid, "firmware_artifact_id": fw, "suite_artifact_id": suite, "board": board})
print("suite:", json.dumps(result_json(started))[:400])
sid = result_json(started)["run_test_suite_id"]
state = wait(lab, sid)
print("suite state:", json.dumps(state)[:1200])
json.dump({"project_id": pid}, open("runs/probe/grader_project.json", "w"))
