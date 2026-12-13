## Building firmware on Chiplab

`build` compiles a project on Chiplab by running a command of your choice over a source archive, in a sandbox with common embedded toolchains.
Its outputs can be passed straight to `run` or downloaded, so firmware can be built and simulated without a local cross-compiler.

### The tool sequence

1. Call `issue_upload_ticket` with the `project_id` and `PUT` a tar archive of the sources to the `upload_url`, as in the [workflow doc](workflow.md#1-get-an-upload-ticket).
   The archive may be compressed with gzip, bzip2 or xz, e.g. `git archive --format=tar -o source.tar HEAD`.
   `git archive` packs only committed files: commit or add separately anything else the build needs, such as local changes or vendored dependencies.
2. Call `build` with:
   - `project_id` — the resolved project id
   - `source_artifact_id` — the `artifact_id` from step 1
   - `command` — the program to run and its arguments, e.g. `["make"]`
3. `build` returns as soon as the build has started, with its `build_id`.
   Call `wait_for_job` with that `build_id` as the `job_id` until it finishes, as for a [run](workflow.md#4-wait-for-the-run-to-finish).
4. Once the build has succeeded, run a firmware it produced by calling `run` with `source_job_id` set to the `build_id` and `artifact_name` set to the artifact's `name`, instead of an `artifact_id`.
   Or download any artifact with `issue_download_ticket`, see [downloading artifacts](workflow.md#downloading-artifacts).
   `run_test_suite` only takes uploaded artifacts, so to [test](testing.md) a built firmware, download it and upload it again.

Each `build` call uses credits, like a `run` (see [pricing](pricing.md)).

### The command

The archive is extracted into the working directory, `/workspace`, and `command` runs there.
It runs without a shell: use `["sh", "-c", "make && ./check.sh"]` for pipes, variables or several steps.
The `command` may be at most 64 KiB in total.

The `command` is stored with the build and shown to every member of the project, so it must not contain secrets.

### Reporting artifacts

Only the files the command reports become artifacts of the build; everything else in the sandbox is discarded.
Report one by appending a JSON line with its `name` and `path` to the file named by the `CHIPLAB_ARTIFACT_MANIFEST` environment variable:

```sh
echo '{"name": "firmware.elf", "path": "build/firmware.elf"}' >> "$CHIPLAB_ARTIFACT_MANIFEST"
```

- Each line holds exactly the `name` and `path` fields, in at most 4096 bytes.
- `name` is a plain file name, without `/` or `\`, unique within the build.
  `stdout` and `stderr` are reserved.
- `path` is absolute or relative to `/workspace`, and must be a regular file, not a directory or symlink.
- At most 64 artifacts are collected, of at most 256 MiB in total.

The command's `stdout` and `stderr` are stored as artifacts of the same names when they are not empty.
Output that is not valid UTF-8 is not preserved, and very long output keeps only its most recent part, of at least 10 MiB; write long logs to a file and report it instead.

While the build runs, `stdout` and `stderr` are refreshed every 10 seconds with everything captured so far.
Reported files also become available while the build runs, up to 16 MiB in total, with the rest stored once the command exits.
Each file is collected only once, so report a file only after the command has finished writing it; later changes to it may be missed.

### The build environment

The command runs as an unprivileged user, with a writable home directory and `/tmp`, and without network access.
The archive must therefore include everything the build needs, such as vendored dependencies, and nothing can be installed.

The build environment is fixed for now; customizing it is planned.
If your project needs something it lacks, tell us in the [public repo's issue tracker](https://github.com/veecle/chiplab/issues).

The image currently provides:

- A stable Rust toolchain with `clippy` and `rustfmt`, and the targets of the [supported boards](boards/index.md): `thumbv6m-none-eabi`, `thumbv7m-none-eabi`, `thumbv7em-none-eabi`, `thumbv7em-none-eabihf`, `thumbv8m.main-none-eabi` and `thumbv8m.main-none-eabihf`.
- The Arm GNU toolchain (`arm-none-eabi-gcc`) with newlib, covering the same cores.
- A host C compiler, binutils, `pkg-config`, `make`, CMake, Ninja, Python 3 and Git.
- `bash`, the GNU core and diff utilities, `find`, `awk`, `grep`, `sed`, `tar`, `gzip`, `xz`, `which` and `/usr/bin/env`.

Anything else is missing, so adapt projects that rely on it:

- There is no `rustup`, so `rust-toolchain.toml` is ignored and nightly features are unavailable.
- Rust dependencies must be vendored, e.g. with `cargo vendor` and the source replacement it prints in `.cargo/config.toml`, and the build run with `cargo build --offline`.
- Tools such as `flip-link`, `cargo-binutils` or `probe-rs` are not installed; drop them from the build configuration, e.g. a `flip-link` linker in `.cargo/config.toml`.

Each build gets 2 CPUs and 4 GiB of memory, and may take at most 30 minutes, including extracting the archive.
When Chiplab is busy, a build may wait for capacity before it starts, without that counting towards its 30 minutes.

### Build outcome

The build succeeds if the command exits with status 0 and every reported artifact could be collected.
It fails, with the reason in `wait_for_job`'s `error`, if:

- the archive cannot be extracted,
- the command exits non-zero, runs out of memory or exceeds the time limit,
- or the command succeeded but a reported artifact is invalid, missing or too large.

The output and reported artifacts are stored even when the build fails, so `stdout` and `stderr` can be downloaded to diagnose it.

### Example

For a Makefile project targeting the `stm32f4_discovery` board, whose `firmware.elf` rule ends with:

```make
   echo '{"name": "firmware.elf", "path": "firmware.elf"}' >> "$$CHIPLAB_ARTIFACT_MANIFEST"
```

call `build` with `"command": ["make"]`, then `run` with:

```json
{
  "project_id": "project_...",
  "source_job_id": "build_...",
  "artifact_name": "firmware.elf",
  "board": { "model": "stm32f4_discovery", "uarts": ["usart2"] }
}
```
