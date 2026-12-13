import json, os, sys
sys.path.insert(0, os.path.dirname(__file__))
from chiplab import Chiplab, load_env, result_json
load_env(); lab = Chiplab()
r = lab.call("ask", {"query": sys.argv[1]})
print(json.dumps(result_json(r), indent=1)[:4000])
