## chiplab-cli

`chiplab-cli` is Chiplab's command-line client: it does from a terminal or script what the MCP tools do.
It currently runs test suites against firmware on a virtual board (see [testing](testing.md)), for example from a CI pipeline (see [CI](ci.md)).
Its source and releases are at https://github.com/veecle/chiplab-cli.

### Installing

Each [release](https://github.com/veecle/chiplab-cli/releases) provides prebuilt binaries for Linux (x86_64 and aarch64, statically linked) and macOS (Apple Silicon):

- `chiplab-cli-x86_64-unknown-linux-musl.tar.gz`
- `chiplab-cli-aarch64-unknown-linux-musl.tar.gz`
- `chiplab-cli-aarch64-apple-darwin.tar.gz`

```sh
curl -fsSLO https://github.com/veecle/chiplab-cli/releases/latest/download/chiplab-cli-x86_64-unknown-linux-musl.tar.gz
curl -fsSLO https://github.com/veecle/chiplab-cli/releases/latest/download/sha256sums.txt
sha256sum --check --ignore-missing sha256sums.txt
tar -xzf chiplab-cli-x86_64-unknown-linux-musl.tar.gz
./chiplab-cli --help
```

macOS has no `sha256sum`; use `shasum -a 256 --check --ignore-missing sha256sums.txt` there.
Replace `latest/download` with `download/<tag>` (e.g. `download/v0.1.0`) to pin a version.

The macOS binary is not signed.
When it is downloaded through a browser, macOS blocks it; remove the quarantine attribute with `xattr -d com.apple.quarantine chiplab-cli`.

It can also be built from source with `cargo`, or run with Nix:

```sh
cargo install --locked --git https://github.com/veecle/chiplab-cli chiplab-cli
nix run github:veecle/chiplab-cli -- --help
```

These build the latest `main`; to build a [release](https://github.com/veecle/chiplab-cli/releases) instead, add `--tag <tag>` to `cargo install` or use `github:veecle/chiplab-cli/<tag>` with Nix.

### Authenticating

The CLI reads a personal access token (`veecle_pat_...`) from the `CHIPLAB_TOKEN` environment variable.
The user creates one under "Personal access tokens" at https://chiplab.veecle.ai/api-keys; you cannot create it, so ask the user for it.
The token acts as the user who created it, with access to all their projects; keep it out of the repository and revoke it on the same page once it is no longer needed.

### Usage

`chiplab-cli --help` lists the commands, and `chiplab-cli <command> --help` describes each command's arguments, output and exit statuses.
Commands take the same inputs as the matching MCP tools: a `project_id` (see [projects](projects.md)), and where a board is needed, a JSON file with the same `board` definition (see [supported boards](boards/index.md)).
