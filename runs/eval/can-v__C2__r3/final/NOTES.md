<!-- C2 proven: lessons only from seed runs whose final firmware passed every hidden test (7 of 9 runs) -->
# NOTES: Rust firmware on STM32F4DISCOVERY (Chiplab, stm32f4xx-hal 0.23)

## Setup
- Build with `cd fw && cargo build --release`. The toolchain is pinned in `rust-toolchain.toml` (1.100.1, thumbv7m-none-eabi). Upload the ELF from the path AGENTS.md gives, not `fw/target`. [button-r1, can-r2, uart-r1]
- Reuse the Chiplab project id in AGENTS.md. Do not create projects. [button-r1, can-r2]
- Fix import and feature errors first. They cascade into misleading inference and "no method on `!`" errors. [can-r1, can-r2]
- CAN needs `features = ["stm32f407", "can", "can1"]` and `bxcan = "0.8"`. Import `bxcan::filter::Mask32`. [can-r1, can-r2, can-r3]
- Interrupts: use `#[interrupt]` from `cortex_m_rt` or the HAL root. If `#[pac::interrupt]` fails, add `stm32f4` 0.16 with `["stm32f407", "rt"]` for the vector table. [uart-r2, uart-r3]
- HAL 0.23 imports: `gpio::ExtiPin`, `gpio::Edge`, `syscfg::SysCfgExt`. Remove unused imports such as `OutputPin`. [button-r1]
- PAC 0.16 registers are methods: `usart.sr()`, `usart.dr()`. [uart-r2, uart-r3]

## Pins and clocks
- USART2 on PA2/PA3 at 115200 baud. Button B1 on PA0, EXTI rising edge. LD4 on PD12, starts low. [button-r1]
- CAN1 on PD0 (RX) and PD1 (TX), AF9. [can-r1, can-r3]
- CAN at 500 kbit/s: set `.pclk1(16.MHz())` and use BTR `0x001C0001` (prescaler 2, BS1 13, BS2 2, SJW 1). This compiled, but no simulator result for this value is reported. [can-r2, can-r3]

## Firmware pattern
- The ISR only sets an `AtomicBool`. The main loop toggles LD4 and prints `LED on`/`LED off`. A held press counts once. [button-r1]
- Receive UART bytes in an RXNE interrupt into a ring buffer, and assemble lines in main. This passed PING/PONG and a six-test suite. [uart-r2, uart-r3]
- Polled receive lost input in two runs. The first byte after `ready` was dropped. [uart-r1, uart-r2]
- `Serial::new` enables TE and RE. Clear PE/FE/NF/ORE errors by reading DR. [uart-r1]

## Chiplab workflow
- Per file: call `issue_upload_ticket`, then `curl --upload-file` to the URL and expect HTTP 200. Tickets expire after 600 s. [can-r1, uart-r1]
- Quick check: `chiplab.run` with `board: {model: "stm32f4_discovery", uarts: ["usart2"]}`. Only UARTs listed in the board config are captured or watched. [button-r1, can-r2, can-r3]
- `run_test_suite` takes `firmware_artifact_id` and `suite_artifact_id`. Suites are Deno tests using `jsr:@std/expect`. [can-r1, uart-r2]
- `wait_for_job` can time out while the job still runs. Call it again with the same id. Suites are capped at 300 s. [can-r1, uart-r1, uart-r3]
- Artifacts include `uart`, `testsuite_stdout`, `testsuite_stderr` and `firmware_uart`. Fetch them with `issue_download_ticket` and curl, then inspect with `od -c`. Check stderr even when the summary passes. [button-r1, can-r3, uart-r2]
- Expected sizes: `ready\r\n` is 7 bytes and `ready\r\nPONG\r\n` is 13. A missing line fails as `internal simulation error` after about 43 s. Read `firmware_uart` to see what was sent. [can-r1, uart-r2]

## Test API
- `getButton("B1")`, `getLed("LD4").state()` (returns "on"/"off"), `getUart("usart2")`, `getCan("can1")`. [button-r1, can-r1]
- `fireEvent.click` presses and releases at one instant. For polled or edge-detected inputs, use `press`, `runForMillis`, then `release`. [button-r1]
- `fireEvent.write(uart, text)` and `fireEvent.sendCanFrame(can, {id: {standard: n}, data})`. [uart-r2, can-r1]
- `runUntilUartLineOn` returns `kind` "matched" or "timed_out". Start waiting before advancing time, or a line printed during `runForMillis` is missed. [button-r1, uart-r2]
- Tests share one simulation. Wait for `ready` once in setup, because per-test waits time out before any command is sent. [button-r1, uart-r2, uart-r3]

## Permissions (don't-ask mode)
- Bash may be denied, including compound commands and piped filters. Use single plain commands. Read on `/mcp/resources/...` may also be denied. Use `chiplab.ask` with a specific question, since placeholder queries return unrelated docs. [can-r2, can-r3, uart-r2, uart-r3]
- Glob and Grep can read crate sources under `~/.cargo/registry/src/index.crates.io-*/`. Use a `**/` pattern. [can-r3, uart-r3]
- Edit and Write work. Remove diagnostic code and grep for its markers before rebuilding. [uart-r1]
