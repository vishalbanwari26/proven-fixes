"""A small MCP client for Chiplab over streamable HTTP.

The harness uses it to grade firmware with tests the agent never sees.
The token comes from the CHIPLAB_API_KEY environment variable and is never printed.
"""

import json
import os

import httpx

URL = "https://chiplab.veecle.ai/mcp"
PROTOCOL = "2025-06-18"


def load_env(path=".env"):
    """Read KEY=VALUE lines into os.environ without echoing them."""
    if not os.path.exists(path):
        return
    for line in open(path):
        line = line.strip()
        if line and not line.startswith("#") and "=" in line:
            key, value = line.split("=", 1)
            os.environ.setdefault(key.strip(), value.strip())


def _parse(response):
    """Return the JSON-RPC message from a plain JSON or an SSE response."""
    kind = response.headers.get("content-type", "")
    if "text/event-stream" in kind:
        message = None
        for line in response.text.splitlines():
            if line.startswith("data:"):
                data = line[5:].strip()
                if data:
                    message = json.loads(data)
        return message
    if not response.text.strip():
        return None
    return response.json()


class Chiplab:
    def __init__(self, timeout=300):
        token = os.environ.get("CHIPLAB_API_KEY")
        if not token:
            raise SystemExit("CHIPLAB_API_KEY is not set (put it in .env)")
        self.http = httpx.Client(timeout=timeout)
        self.headers = {
            "Authorization": f"Bearer {token}",
            "Accept": "application/json, text/event-stream",
            "Content-Type": "application/json",
        }
        self.next_id = 1
        self._initialize()

    def _send(self, method, params=None, notify=False):
        body = {"jsonrpc": "2.0", "method": method}
        if params is not None:
            body["params"] = params
        if not notify:
            body["id"] = self.next_id
            self.next_id += 1
        response = self.http.post(URL, headers=self.headers, json=body)
        response.raise_for_status()
        session = response.headers.get("mcp-session-id")
        if session:
            self.headers["Mcp-Session-Id"] = session
        if notify:
            return None
        message = _parse(response)
        if message and "error" in message:
            raise RuntimeError(f"{method} failed: {message['error']}")
        return message["result"] if message else None

    def _initialize(self):
        self._send("initialize", {
            "protocolVersion": PROTOCOL,
            "capabilities": {},
            "clientInfo": {"name": "proven-fixes-grader", "version": "0.1"},
        })
        self.headers["MCP-Protocol-Version"] = PROTOCOL
        self._send("notifications/initialized", notify=True)

    def tools(self):
        return self._send("tools/list", {})["tools"]

    def call(self, name, arguments=None):
        return self._send("tools/call", {"name": name, "arguments": arguments or {}})

    def resources(self):
        return self._send("resources/list", {}).get("resources", [])

    def read(self, uri):
        return self._send("resources/read", {"uri": uri})


def result_json(result):
    """Tool results carry JSON in structuredContent or as text."""
    if result.get("structuredContent") is not None:
        return result["structuredContent"]
    text = "\n".join(p.get("text", "") for p in result.get("content", []) if p.get("type") == "text")
    try:
        return json.loads(text)
    except ValueError:
        return {"text": text, "isError": result.get("isError")}


def upload(lab, project_id, path):
    ticket = result_json(lab.call("issue_upload_ticket", {"project_id": project_id}))
    with open(path, "rb") as handle:
        response = httpx.put(ticket["upload_url"], content=handle.read(), timeout=120)
    response.raise_for_status()
    return ticket["artifact_id"]


def wait(lab, job_id, limit=600):
    import time
    start = time.time()
    while True:
        state = result_json(lab.call("wait_for_job", {"job_id": job_id, "timeout": 60}))
        if state.get("status") != "running" or time.time() - start > limit:
            return state
