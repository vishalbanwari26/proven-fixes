# proven-fixes

Do notes from earlier agent runs help the next agent write firmware, and does it matter which
notes you keep?

Chiplab runs firmware on simulated boards and plans a corpus: every run compounds into ground
truth, and agents inherit every run before them. Veecle's blog covered a March 2026 paper,
IoT-SkillsBench: on ESP-IDF, skills an LLM wrote from memory took the score from 31 of 42 tasks
to 27 of 42, while skills people wrote after watching the model fail took it to 41 of 42.
This repo tries the step in between on Chiplab itself: notes written by a model from earlier
agent runs, where only fixes that passed hidden tests are kept. Can a platform write the
"after watching it fail" note on its own?

## Result

48 held-out runs, Haiku without the test tool, full pass = all 6 hidden tests:

| notes the agent got | full pass | 95% CI (Wilson) | button-v | can-v | uart-v | mean cost |
|---|---|---|---|---|---|---|
| C0 none | 6 of 12 | 25% to 75% | 0 of 4 | 3 of 4 | 3 of 4 | $0.023 |
| C1 written from memory | 8 of 12 | 39% to 86% | 0 of 4 | 4 of 4 | 4 of 4 | $0.026 |
| **C2 proven by hidden tests** | **12 of 12** | **76% to 100%** | **4 of 4** | 4 of 4 | 4 of 4 | **$0.019** |
| C3 ungated, from every run | 11 of 12 | 65% to 99% | 3 of 4 | 4 of 4 | 4 of 4 | $0.019 |

- Proven notes against no notes: 12 of 12 against 6 of 12 (Fisher exact, two-sided, p = 0.014).
- The difference is the button task. A simulated click presses and releases at one instant, so
  firmware that polls the pin never sees it; only an edge interrupt does. Without the test tool
  an agent cannot find this out by trying. All 8 runs with no notes or notes from memory polled
  the pin with a debounce and failed (2 of 6 tests each). All 4 runs with proven notes used an
  EXTI interrupt and passed (4 of 4 against 0 of 8, p = 0.002).
- The notes Haiku wrote from memory say to poll and debounce the button. That is good advice for
  a real button and wrong for this simulator.
- Ungated notes also carried the lesson of the failed seed runs ("debounce both edges", "hold the
  button in your tests"). Three ungated runs used the interrupt and passed; the fourth polled with
  a debounce and failed. One run is not evidence that the gate matters: C2 against C3 is
  12 of 12 against 11 of 12 (p = 1.0). It is the failure mode the gate exists for.
- Proven notes made runs cheaper: 24 turns and $0.019 per run on average, against 29 turns and
  $0.023 with no notes.

Per run results are in [results/eval.md](results/eval.md) and `runs/eval/*/result.json`; every
transcript is in `runs/` (presigned upload URLs removed).


## Setup

- **Agent:** Claude Haiku in headless Claude Code (`claude -p`), Rust firmware with
  stm32f4xx-hal 0.23 for the simulated STM32F4DISCOVERY (`stm32f4_discovery` on Chiplab).
- **Tasks:** three task families, each with a seed version and a held-out variant that has
  other ids, words, LEDs or arithmetic but the same pitfalls ([tasks/](tasks)).
  - button: a click on B1 toggles an LED and reports it over USART2
  - uart: a line-based command shell on USART2, with several commands in one burst
  - can: answer CAN frames with one standard id, ignore everything else
- **Grader:** hidden Deno test suites run through Chiplab's `run_test_suite`
  ([grader/tests/](grader/tests)). A run counts as passed only at 6 of 6. A reference firmware
  for every task and variant passes 6 of 6 ([reference/](reference)), so every task is solvable.
- **Seed phase:** 9 runs (3 tasks x 3) with every Chiplab tool, including `run_test_suite` for
  the agent's own tests.
- **Notes:** written by one distiller (Haiku, same prompt, same 450-word cap)
  ([harness/distill.py](harness/distill.py)):
  - **C0** no notes
  - **C1** notes Haiku writes from memory before any run, the SkillsBench-style baseline
    ([notes/C1-from-memory.md](notes/C1-from-memory.md))
  - **C2** proven notes: lessons only from seed runs whose final firmware passed every hidden
    test, each tagged with its runs ([notes/C2-proven.md](notes/C2-proven.md))
  - **C3** ungated notes: lessons from every seed run, passed or not
    ([notes/C3-ungated.md](notes/C3-ungated.md))
- **Eval phase:** the three held-out variants x 4 conditions x 4 repetitions = 48 runs, without
  `run_test_suite`. The agent can still build, upload, run and read UART output, but it cannot
  press the button or send UART or CAN input. That is the setup where Veecle's benchmark found
  mid-range models turn into a coin flip.

## Isolation

Each agent run gets a fresh folder outside this repo, a fresh Chiplab project, and:

- `--setting-sources ""`, `--strict-mcp-config` with only Chiplab, `--disable-slash-commands`,
  auto-memory off: no user settings, hooks, plugins, skills, memory or other MCP servers.
  Checked with a probe run ([harness/isolation_check.py](harness/isolation_check.py)).
- `--permission-mode dontAsk` with an allow list: file tools only inside the run's folder and
  `~/.cargo/registry/src` (crate sources), shell only for cargo, curl and read-only commands.
- The Chiplab key sits in a temporary MCP config outside the run's folder, deleted after the
  run, and is not in the agent's environment. Every transcript is scanned for the key, the
  secrets folder, the hidden tests and this repo's path ([harness/agent_run.py](harness/agent_run.py)).

## What the simulator does differently

Two findings from writing the reference firmware, with evidence:
[notes/sim-findings](notes/sim-findings/README.md).

- TIM2 counts at about 10 MHz whatever the clock tree says. A 200 ms timer fires every
  ~325 ms at 16 MHz and every ~1700 ms at 168 MHz. A timer task was dropped for this reason:
  the fix that passes in simulation would be wrong on the board.
- Bytes that reach USART2 while the firmware is busy are lost without an overrun flag.

## Run it

```bash
echo "CHIPLAB_API_KEY=..." > .env     # a Chiplab API key, never committed
uv run --with httpx python harness/grade.py button reference/button.elf
python3 harness/batch.py seed --slots 3 --reps 3
python3 harness/distill.py runs/seed
python3 harness/batch.py eval --slots 3 --reps 4
python3 harness/analyze.py eval
```

## Limits

- Small numbers: 4 runs per cell, 12 per condition. The button result is large enough to read;
  the gated against ungated comparison is not.
- One model (Claude Haiku), one board, three task families. CAN and UART variants were close to
  the ceiling in every condition, so they say little about the notes.
- The seed phase ran twice. In the first batch, agents were refused `cd` and reads outside their
  folder, so several could not read the HAL sources or the build output. That batch is kept in
  `runs/seed-v1-friction`; the notes come from the second batch, run with the same settings as
  the evaluation. Both note sets still carry a few permission tips from that friction.
- The notes came out longer than the 450-word cap: 549 words (C1), 622 (C2), 674 (C3).
- "Proven" means proven in simulation. The hidden tests run on the same simulator, so a fix that
  only works there would pass the gate too; see the TIM2 finding.
- Agents could ask Chiplab's knowledge base (`ask`) and fetch its public docs with curl, but not
  read MCP resources directly, as in Veecle's own CI example.
- 57 counted agent runs made 296 Chiplab tool calls; the agents cost $1.84 in total, including
  the first seed batch. Median evaluation run: 114 seconds.


## License

MIT. `template/fw` and the reference firmware start from Veecle's
[chiplab](https://github.com/veecle/chiplab) STM32F4 example (MIT, Veecle GmbH; see
`template/fw/LICENSE-chiplab`).
