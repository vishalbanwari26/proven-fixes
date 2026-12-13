import json, os, sys
sys.path.insert(0, os.path.dirname(__file__))
from chiplab import Chiplab, load_env
load_env(); lab = Chiplab()
os.makedirs("runs/probe/docs", exist_ok=True)
for res in json.load(open("runs/probe/resources.json")):
    uri = res["uri"]; name = uri.split("/resources/")[1].replace("/", "_")
    out = lab.read(uri)
    text = "\n".join(c.get("text", "") for c in out.get("contents", []))
    open(f"runs/probe/docs/{name}", "w").write(text)
    print(name, len(text))
for t in json.load(open("runs/probe/tools.json")):
    print("TOOL", t["name"], json.dumps(t.get("inputSchema", {}).get("properties", {}))[:300])
