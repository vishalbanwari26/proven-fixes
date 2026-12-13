Chiplab is an MCP platform that lets AI agents simulate and validate firmware on virtual instances of real target chips — without physical hardware.

The MCP endpoint is `https://chiplab.veecle.ai/mcp`.
Any MCP-compatible client (Cursor, OpenCode, Claude Code, etc.) can connect to it directly.

## What you can do today

- **Ask** — query the Chiplab knowledge base for chip-specific gotchas, validated fixes, and usage help.
- **Create a project** — identify your firmware repository or setup with a user-facing `name` and an optional agent-owned `description` for recovery metadata, so its artifacts, runs, and knowledge stay grouped and shared across sessions.
- **Upload and run** — upload a compiled ELF binary and run it on a virtual chip.
  Chiplab boots the chip, runs your firmware for a bounded time, and returns the UART output.
- **Build** — compile firmware from a source archive with Chiplab's embedded toolchains, then run the result directly.
  See the [building doc](building.md).
- **Test** — run a TypeScript test suite that drives the simulation and asserts on the firmware's behaviour.
  See the [testing doc](testing.md).

The agent workflow is: resolve the project id (create one if needed), get an upload ticket, PUT the ELF binary, start the run, then wait for it to finish.
To build on Chiplab instead, PUT a source archive and start a build, then run its output.
See the [projects doc](projects.md), the [workflow docs](workflow.md) and the [building doc](building.md) for details.

## How it works

Chiplab runs your firmware on a virtual instance of the actual target chip — not a generic CPU emulation.
Same binary, same peripherals, same interrupt timing as the physical board.
Cross-compile on your side and upload the binary, or have Chiplab build it for you.

Every run feeds into a shared corpus.
The next agent that queries Chiplab inherits what came before — fixes, failure patterns, and chip-specific knowledge accumulate across teams and projects.

## Supported chips

STM32 and Nordic nRF families today, with more on the roadmap.
See [supported boards](boards/index.md) for the full list of `board.model` values.

## Getting started

The public repo at https://github.com/veecle/chiplab has ready-to-run examples for various boards and frameworks.
See the [getting-started doc](getting-started.md) for details.
