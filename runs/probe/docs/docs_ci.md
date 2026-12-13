## Running Chiplab in CI

[`chiplab-cli`](cli.md) runs the same TypeScript test suites you run with `run_test_suite` (see [testing](testing.md)) as a CI pipeline step.
The step fails when a test fails or the suite does not run to completion, and the run's artifacts can be kept by the CI.
This page covers setting it up in GitHub Actions.

### Setup

- **Token:** the user creates a personal access token (see [authenticating](cli.md#authenticating)), preferably a dedicated one named after the pipeline so it can be revoked on its own, and stores it as a repository secret named `CHIPLAB_TOKEN`.
  You cannot create the token or the secret; ask the user to do both.
- **Project:** use the `project_id` already stored for the repository (see [projects](projects.md)).
- **Board:** commit a JSON file with the `board` definition (see [supported boards](boards/index.md)).
- **Test suite:** commit the suite file.
- **Firmware:** build the ELF in an earlier step of the same job.

### Example workflow

```yaml
name: chiplab

on:
  pull_request:

jobs:
  test:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7

      # Build the firmware ELF here.

      - name: Install chiplab-cli
        run: |
          dir=$(mktemp -d "$RUNNER_TEMP/chiplab-cli.XXXXXX")
          cd "$dir"
          curl -fsSLO https://github.com/veecle/chiplab-cli/releases/latest/download/chiplab-cli-x86_64-unknown-linux-musl.tar.gz
          curl -fsSLO https://github.com/veecle/chiplab-cli/releases/latest/download/sha256sums.txt
          sha256sum --check --ignore-missing sha256sums.txt
          tar -xzf chiplab-cli-x86_64-unknown-linux-musl.tar.gz
          echo "$dir" >> "$GITHUB_PATH"

      - name: Run test suite
        env:
          CHIPLAB_TOKEN: ${{ secrets.CHIPLAB_TOKEN }}
        run: |
          chiplab-cli run-test-suite \
            --project <project_id> \
            --firmware path/to/firmware.elf \
            --test-suite tests/chiplab.test.ts \
            --board chiplab-board.json \
            --download-dir chiplab-artifacts

      - name: Upload artifacts
        if: ${{ !cancelled() }}
        uses: actions/upload-artifact@v7
        with:
          name: chiplab-artifacts
          path: chiplab-artifacts
```

- The example installs the latest release, which keeps the pipeline current; to pin a version instead, replace `latest/download` with `download/<tag>` (see [installing](cli.md#installing)).
- Upload the artifacts even when the test step fails: `testsuite_stderr` and `firmware_uart` are where to look when it does (see [reading the result](testing.md#reading-the-result)).
- See `chiplab-cli run-test-suite --help` for the remaining options, such as machine-readable output.
- For a complete workflow running in production, see [`chiplab-smoke.yml`](https://github.com/veecle/chiplab/blob/main/.github/workflows/chiplab-smoke.yml) in the public Chiplab repository.

### Notes

- Every run uses credits (see [pricing](pricing.md)); choose triggers accordingly, e.g. pull requests rather than every push.
- The test suite [limits](testing.md#limits) apply as they do over MCP.
