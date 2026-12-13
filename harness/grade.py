"""Grade a firmware ELF with a task's hidden test suite on Chiplab.

The suite lives in grader/tests and is never shown to the agent.
Usage: python harness/grade.py <task> <elf> [out.json]
"""

import json
import os
import re
import sys

import httpx

sys.path.insert(0, os.path.dirname(__file__))
from chiplab import Chiplab, load_env, result_json, upload, wait  # noqa: E402

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BOARD = {"model": "stm32f4_discovery", "uarts": ["usart2"]}


def grader_project():
    return json.load(open(os.path.join(ROOT, "runs/probe/grader_project.json")))["project_id"]


def download(lab, job_id, name):
    ticket = result_json(lab.call("issue_download_ticket", {"job_id": job_id, "artifact_name": name}))
    url = ticket.get("download_url")
    if not url:
        return ""
    response = httpx.get(url, timeout=60)
    return response.text if response.status_code == 200 else ""


def per_test(junit):
    """Pass or fail per test case from the junit report."""
    cases = {}
    for match in re.finditer(r'<testcase[^>]*name="([^"]+)"[^>]*?(/>|>(.*?)</testcase>)', junit, re.S):
        name, body = match.group(1), match.group(3) or ""
        cases[name] = "failure" not in body and "error" not in body
    return cases


def grade(task, elf):
    load_env(os.path.join(ROOT, ".env"))
    lab = Chiplab()
    project = grader_project()
    suite = upload(lab, project, os.path.join(ROOT, "grader/tests", f"{task}.test.ts"))
    firmware = upload(lab, project, elf)
    started = result_json(lab.call("run_test_suite", {
        "project_id": project, "firmware_artifact_id": firmware,
        "suite_artifact_id": suite, "board": BOARD,
    }))
    job = started["run_test_suite_id"]
    state = wait(lab, job)
    summary = (state.get("result") or {}).get("summary") or {}
    junit = download(lab, job, "junit.xml")
    uart = download(lab, job, "firmware_uart")
    return {
        "task": task,
        "job_id": job,
        "status": state.get("status"),
        "error": state.get("error"),
        "passed": summary.get("passed", 0),
        "planned": summary.get("planned", 0),
        "tests": per_test(junit),
        "uart_head": uart[:600],
    }


if __name__ == "__main__":
    report = grade(sys.argv[1], sys.argv[2])
    if len(sys.argv) > 3:
        json.dump(report, open(sys.argv[3], "w"), indent=2)
    print(json.dumps({k: report[k] for k in ("task", "status", "error", "passed", "planned", "tests")}))
