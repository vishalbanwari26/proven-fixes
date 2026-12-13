## Testing firmware with TypeScript test suites

`run_test_suite` runs a TypeScript test suite against your firmware on a virtual board and reports which tests passed.
The suite drives the simulation: the board stays paused until the suite tells it to run.

### The API

The suite gets two globals, `simulation` and `fireEvent`; their type definitions are at [`chiplab.d.ts`](https://chiplab.veecle.ai/mcp/resources/schemas/chiplab.d.ts).
Virtual time advances only inside the awaited calls below; between them the board is frozen.

- `simulation.runForMillis(millis)` runs for `millis` of virtual time.
- `simulation.runUntilUartLine(expected, maxMillis)` runs until a line containing `expected` appears on any listed UART, or `maxMillis` elapses.
  `simulation.runUntilUartLineOn(uart, expected, maxMillis)` does the same but only watches `uart`.
  It resolves to `{ kind: "matched" }` or `{ kind: "timed_out" }`.
- `simulation.runUntilCanFrame(can, matcher, maxMillis)` runs until `can` sends a frame matching `matcher`, or `maxMillis` elapses (see [CAN](#can)).

All take 1 to 60000 ms.

### Peripherals

Peripherals on the board are looked up on `simulation`, for example `simulation.getLed(name?)`, and driven with `fireEvent`.
The methods for each kind are in [`chiplab.d.ts`](https://chiplab.veecle.ai/mcp/resources/schemas/chiplab.d.ts); buttons, LEDs, UARTs and CAN controllers are available so far.

- The names come from the board definition, for example `B1` and `LD4` on `stm32f4_discovery`; each board's page in [supported boards](boards/index.md) lists them.
- UARTs are the ones listed in the job's `board.uarts`, named by their id, for example `usart2`; `simulation.getAllUarts()` returns all of them.
- Without a `name`, a lookup succeeds only if the board has exactly one peripheral of that kind.
- If nothing matches, or several match and no `name` picks one, the lookup throws and the message lists the available names.

Actions such as `fireEvent.click` happen at the current virtual instant, while the board is paused, and the firmware reacts when time next advances.
`fireEvent.click` presses and releases the button at that same instant, so firmware that polls the input level never sees it; only edge-triggered code, such as a GPIO interrupt handler, does.
To hold a button across virtual time, call `fireEvent.press`, advance time, then call `fireEvent.release`.

`fireEvent.write(uart, data)` sends `data` to the firmware over `uart`: a string, sent as UTF-8, such as `"help\r\n"` for a command shell, or a `Uint8Array` for binary protocols.
The firmware reads it when time next advances.
Write only after the firmware has set up the UART, for example after waiting for its ready message; bytes sent earlier may be lost.

#### CAN

CAN controllers are named as on the board, for example `can1`; the boards that have them are listed on each board's page in [supported boards](boards/index.md).
`simulation.getAllCans()` returns all of them.

`fireEvent.sendCanFrame(can, { id, data })` delivers a data frame to the firmware when time next advances.
`id` is `{ standard: 0x123 }` for an 11-bit id or `{ extended: 0x1abcdef0 }` for a 29-bit one; the two formats are different ids on the bus.
`data` is a `Uint8Array` or an array of bytes such as `[0x01, 0xff]`.
The controller's acceptance filters apply, so send only after the firmware has set them up; earlier frames are dropped.

`simulation.runUntilCanFrame(can, matcher, maxMillis)` resolves to `{ kind: "matched", frame }` or `{ kind: "timed_out" }`.
A field left out of `matcher` matches anything, and `data` must match exactly.
`frame.remote` marks a remote frame, which has no data, so an empty `data` also matches remote frames.
`frame` holds the whole frame, so match on the id and check the payload afterwards:

```ts
const can = await simulation.getCan("can1");
const outcome = await simulation.runUntilCanFrame(can, { id: { standard: 0x123 } }, 1000);
if (outcome.kind !== "matched") throw new Error("no status frame");
expect(outcome.frame.data[0]).toBeGreaterThan(20);
```

### Writing a suite

A suite is one TypeScript file, run with `deno test`:

```ts
import { expect } from "jsr:@std/expect";

Deno.test("firmware greets", async () => {
  const outcome = await simulation.runUntilUartLine("Hello world!", 10000);
  expect(outcome.kind).toBe("matched");
});
```

- Tests are written with `Deno.test`, or `describe`/`it` from `jsr:@std/testing/bdd`.
- The only imports available are `jsr:@std/testing/bdd`, `jsr:@std/expect` and `zod`.
- No network, npm packages, or imports of other files.
- The suite is type-checked before it runs.

The server provides the `simulation` types itself; the suite must not reference `chiplab.d.ts`.
Only the suite file is uploaded and it is checked without network access, so a `/// <reference>` to the definitions, by local path or URL, fails to resolve and the suite does not compile.

For local editor support, point the project's `deno.json` at the published definitions instead, so they stay up to date:

```json
{ "compilerOptions": { "types": ["https://chiplab.veecle.ai/mcp/resources/schemas/chiplab.d.ts"] } }
```

Local `deno check` then needs `--allow-import` to fetch them.

#### Pinning a version

`/mcp/resources/schemas/chiplab.d.ts` always holds the latest definitions; its `@version` tag says which version they are.
Each version is also published at `/schemas/chiplab/v<version>/chiplab.d.ts`, whose content never changes.

### Running it

1. Resolve the `project_id` (see [projects](projects.md)).
2. Upload the firmware ELF and the suite file, each via `issue_upload_ticket` (see [workflow](workflow.md)).
   A firmware [built on Chiplab](building.md) has to be downloaded and uploaded again, as `run_test_suite` does not take a build's output directly.
3. Call `run_test_suite` with `project_id`, `firmware_artifact_id`, `suite_artifact_id` and `board`.
   `board` is the same as for `run` (see [supported boards](boards/index.md)); only the listed `uarts` are watched by `runUntilUartLine` and available to the suite.
4. Pass the returned `run_test_suite_id` as `job_id` to `wait_for_job`; call it again while `status` is `running`.

Outside MCP, e.g. in CI, [`chiplab-cli`](cli.md) does all of this in one command (see [CI](ci.md)).

### Reading the result

A `succeeded` job means the suite ran, not that it passed:

| Outcome | `wait_for_job` response |
|---|---|
| Suite ran | `status: succeeded`, `result.summary` has `planned`, `passed` and `failed` counts |
| Suite did not compile or threw before any test ran | `status: succeeded`, `result.summary` is `null`; read `testsuite_stderr` |
| Suite exceeded its [time limit](#limits) | `status: failed`, `error: test suite timed out after 300s`, no `result`; see [failed runs](#failed-runs) |
| Simulation failed and the run was aborted | `status: failed`, `error: internal server error`, no `result`; see [failed runs](#failed-runs) |

Top-level `artifacts` lists what can be downloaded with `issue_download_ticket`, passing the `run_test_suite_id` as `job_id` and an entry's `name` as `artifact_name`:

- `testsuite_report`: the test runner's own report, verbatim; its format is not guaranteed.
- `testsuite_stdout`, `testsuite_stderr`: the suite's output, including `console.log`.
- `firmware_uart`: the firmware's UART output.
- `simulator_stdout`, `simulator_stderr`: simulator logs.

Empty artifacts are omitted.

While the job is still `running`, every 10 seconds the output artifacts that changed are stored again with everything captured so far (the suite's output up to its last complete line), so `wait_for_job` already lists them.
Download them to follow a long suite, or to spot a suite or firmware that stopped making progress: an artifact whose `size` and `modified_at` stop changing has produced nothing new.
They are replaced by their final versions once the job settles, and `testsuite_report` only appears then.
If the job fails, an artifact may keep its last partial version (see [failed runs](#failed-runs)).

### Failed runs

A failed job has no `result`.
The same top-level `artifacts` field lists output captured up to the failure.
An artifact whose final version could not be stored keeps the partial version last stored while the job was `running`, so it may miss up to the last 10 seconds of output.
Request them with `issue_download_ticket`; a ticket is issued for any name, so an artifact missing from the list can still be requested by name, though fetching one that was not stored fails.
Once the simulation has failed, the suite's remaining simulation calls throw, so `testsuite_stderr` and `simulator_stderr` are the first places to look for the original error.

### Limits

- The whole suite has 5 minutes of wall-clock time; exceeding it fails the job with `test suite timed out after 300s` (see [failed runs](#failed-runs)).
- `runUntilUartLine` and `runUntilUartLineOn` only match lines that end after the call starts, though such a line may have begun before it, and `expected` must not contain line terminators (`\n` or `\r`).
- `fireEvent.write` takes up to 1024 bytes of UTF-8 per call.
- `runUntilCanFrame` only matches frames sent after the call starts.
- CAN frames carry up to 8 bytes; only classic data frames can be sent, not remote frames or CAN FD.
- Firmware crashes are not reported: the firmware stops printing and `runUntilUartLine` times out.
- Steps (`t.step`) and nested `it` count as tests of their own, named `parent > step`, alongside the test that contains them.
