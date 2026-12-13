"""List Chiplab's tools and resources and save the help text, so the harness is built on what the server really exposes."""

import json
import os
import sys

sys.path.insert(0, os.path.dirname(__file__))
from chiplab import Chiplab, load_env  # noqa: E402

OUT = "runs/probe"


def text_of(result):
    return "\n".join(part.get("text", "") for part in result.get("content", []) if part.get("type") == "text")


def main():
    load_env()
    os.makedirs(OUT, exist_ok=True)
    lab = Chiplab()
    tools = lab.tools()
    json.dump(tools, open(f"{OUT}/tools.json", "w"), indent=2)
    print("tools:")
    for tool in tools:
        print(" ", tool["name"], "|", (tool.get("description") or "").splitlines()[0][:110])
    try:
        resources = lab.resources()
        json.dump(resources, open(f"{OUT}/resources.json", "w"), indent=2)
        print("resources:")
        for res in resources:
            print(" ", res.get("uri"), "|", res.get("name"))
    except Exception as error:  # some servers expose no resources
        print("resources: none", error)


if __name__ == "__main__":
    main()
