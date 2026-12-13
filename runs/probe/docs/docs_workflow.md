## Running firmware on Chiplab

The simulation workflow has four steps: get an upload ticket, upload the ELF binary, start the run, then wait for it to finish.

Some tools in this workflow take a `project_id`.
Resolve the project id first (see the [projects doc](projects.md)), then pass it when required.

### 1. Get an upload ticket

Call `issue_upload_ticket` with:

- `project_id` — the resolved project id

It returns:

- `upload_url` — a time-limited presigned URL (valid for 10 minutes)
- `artifact_id` — the identifier to use when running the firmware

The uploaded artifact is scoped to the project it was issued for.
Use it only with that same `project_id`; an `artifact_id` is not valid across projects.

### 2. Upload the ELF binary

`PUT` the raw binary to the `upload_url`.
No authentication header is needed — the URL itself is presigned.

```
curl --upload-file firmware.elf UPLOAD_URL
```

The binary must be a compiled ELF file for the target chip.
Cross-compile it on your side, or have Chiplab build it and run the output directly, see the [building doc](building.md).

### 3. Start the run

Call `run` with:

- `project_id` — the resolved project id
- `artifact_id` — the `artifact_id` from step 1.
  To run an output of an earlier job instead, such as a firmware from a [build](building.md), pass `source_job_id` and `artifact_name` in place of `artifact_id`
- `board` — `{ "model": model, "uarts": [...] }`, e.g. `{ "model": "stm32f4_discovery", "uarts": ["usart2"] }`.
  See [supported boards](boards/index.md) for `model` values and UART capture.

The simulation runs in the background, so `run` returns as soon as it has started, with:

- `run_id` — identifier for this simulation run

### 4. Wait for the run to finish

Call `wait_for_job` with:

- `job_id` — the `run_id` from step 3
- `timeout` — optional, how many whole seconds to wait (capped by the server)

It blocks until the run finishes or the timeout elapses, and returns:

- `status` — `running`, `succeeded` or `failed`
- `input` — the artifact and board the run was started with, so a run started earlier can be identified without having made the call that started it
- `result` — empty for a succeeded run; see `artifacts` for what it produced
- `error` — for a failed run, what went wrong
- `artifacts` — the artifact files stored for the run so far (may be empty), each with its `name`, `size` and `modified_at`.
  While the run is still going the list may change until it settles: the output artifacts are refreshed every 10 seconds with everything captured so far.
  For a failed run, an artifact may keep that partial version, missing up to the last 10 seconds of output.
  An artifact missing from the list can still be requested by name with `issue_download_ticket`

A response with `status: running` (and `timed_out: true`) means the run is still going: call again to keep waiting.
The call is read-only and repeatable, so waiting again for a finished run returns the same response immediately.

The simulation runs for a bounded virtual time (default 5 seconds).
If the firmware completes or panics before that, the run finishes early.

### Building firmware

To compile firmware on Chiplab instead of uploading a binary, use `build`; see the [building doc](building.md).

### Running a test suite

To test firmware with a TypeScript suite instead of a fixed-time run, use `run_test_suite`; see the [testing doc](testing.md).

### Listing past jobs

Runs and builds are recorded against their project, so earlier work stays reachable in later sessions.
Call `list_jobs` with:

- `project_id` — the resolved project id
- `kind` — optional, `run`, `run_test_suite` or `build` to list one kind only; omit it to list all jobs, including test-suite runs
- `created_before` — optional RFC 3339 timestamp, listing only jobs started before it

It returns a page of jobs, most recently started first, each with its `job_id`, `status` and `created_at`.
When `more_available` is true there may be more: call again with `created_before` set to the `created_at` of the last job listed to continue with the ones before it.

Listings never carry job results — pass a `job_id` to `wait_for_job` to read what that job produced.

### Downloading artifacts

To read the content of an artifact, call `issue_download_ticket` with:

- `job_id` — the `run_id`, `run_test_suite_id` or `build_id` of the job.
- `artifact_name` — the `name` of one of the entries in the `artifacts` list of the `wait_for_job` response

It returns a `download_url` — a time-limited presigned URL.
`GET` the URL to receive the artifact bytes as the response body.
No authentication header is needed — the URL itself is presigned.

```
curl DOWNLOAD_URL -o artifact.out
```

### Using ask for help

Call `ask` at any point to query the Chiplab knowledge base for chip-specific fixes, gotchas, and architecture decisions.
