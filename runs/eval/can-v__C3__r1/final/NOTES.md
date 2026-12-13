<!-- C3 ungated: lessons from all 9 seed runs -->
# Chiplab STM32F4DISCOVERY Firmware Notes

## Tools and permissions
- Don't-ask mode often denies Bash, including compound commands, pipes, `cp`, and `cat`. Use Read/Glob/Grep/Edit/Write, and make one simple Bash call at a time. [button-r1, button-r2, uart-r1, uart-r3]
- Reads of `/mcp/resources` docs can be denied. Use `chiplab.ask` with a specific question, since placeholder queries return unrelated docs. [button-r2, can-r3]
- Glob/Grep crate sources under `~/.cargo/registry/src/index.crates.io-*/` with a recursive `**/` pattern. [can-r3, uart-r3]
- Never Read a compiled ELF; the output is binary noise. [button-r3]

## Build
- `cd fw && cargo build --release`. `rust-toolchain.toml` pins 1.100.1 and thumbv7m-none-eabi. [button-r2, uart-r1]
- Upload the ELF from the scratchpad target directory named in AGENTS.md, not `fw/target`. [button-r3, can-r2]
- Reuse the Chiplab project id from AGENTS.md. Create no other projects. [button-r1, can-r2]
- Fix import and feature errors first. Cascades such as "diverging inference variable" then disappear. [can-r1, can-r2]

## HAL 0.23
- CAN needs `features = ["stm32f407", "can", "can1"]` and `bxcan = "0.8"` (already in the lock). Import `bxcan::filter::Mask32`. [can-r1, can-r2, can-r3]
- Set the clock explicitly: `Config::hsi().sysclk(16.MHz()).pclk1(16.MHz())`. [can-r3]
- Imports: `gpio::ExtiPin`, `gpio::Edge`, `syscfg::SysCfgExt`. Remove unused imports to clear warnings. [button-r1]
- Pin methods: `into_pull_down_input`, `into_push_pull_output`, `is_high`, `set_high`, `set_low`, `toggle`. There is no `is_low` or `is_set_high`. [button-r2, button-r3]
- `#[pac::interrupt]` does not resolve with the `stm32f407` feature alone. Use `stm32f4xx_hal::interrupt`. [uart-r2, uart-r3]
- PAC registers are methods: `usart.sr()`, `usart.dr()`. [uart-r2, uart-r3]
- `Serial::new` enables TX and RX. Read DR to clear overrun and framing errors. [uart-r1, uart-r3]

## Designs that passed
- Button B1 is PA0, active-high with pull-down, using an EXTI rising edge. The ISR sets an `AtomicBool`, and the main loop toggles LD4 (PD12, starts low). Debounce both edges so a held press counts once. [button-r1, button-r2]
- USART2 is on PA2/PA3 at 115200. Receive in an RXNE interrupt into a ring buffer. Polled reads lost the first byte of `PING`. [uart-r2, uart-r3]
- CAN1 is on PD0 (RX) and PD1 (TX), AF9. 500 kbit/s on 16 MHz APB1 uses BTR `0x001C0001` (BRP 2, 16 tq, 87.5%). [can-r1, can-r3]

## Chiplab workflow
- `issue_upload_ticket`, then `curl --upload-file` (HTTP 200 means success), then `run` or `run_test_suite` with artifact ids. Tickets expire after 600 s. [button-r2, can-r1, uart-r1]
- Board config: `{model: "stm32f4_discovery", uarts: ["usart2"]}`. UARTs not listed are not recorded. [button-r3, can-r3]
- `wait_for_job` can time out while the job still runs. Call it again with the same id. Suites are capped at 300 s. [can-r1, uart-r1, uart-r3]
- A `failed` status with "internal server error" can still come with artifacts. Check them first. [button-r2, button-r3]
- Download `uart`/`firmware_uart`, `testsuite_stdout`, `testsuite_stderr`, and `junit.xml` with `issue_download_ticket` and curl. Read all of them on failure, because stderr can be non-empty on a pass. [button-r1, button-r2, can-r3]
- Check exact bytes with `od -c`. `ready\r\n` is 7 bytes. [button-r2, uart-r2]

## Test suite API (Deno, `jsr:@std/expect`)
- `simulation.getButton("B1")`, `getLed("LD4")`, `getUart("usart2")`, `getCan("can1")`. `led.state()` returns "on" or "off". [button-r1]
- `fireEvent.click` presses and releases at one frozen instant, so polling code never sees it. Use `press`, `runForMillis` longer than the debounce window, then `release`. [button-r1, button-r2, button-r3]
- Start `runUntilUartLineOn(uart, text, ms)` before advancing time. A line printed during an earlier `runForMillis` is missed. [button-r1, button-r2]
- Tests in one suite share a simulation. Wait for `ready` once in setup, or later tests time out. [button-r1, uart-r2, uart-r3]
- A line that never prints fails as "internal simulation error" after about 43 s. Read `firmware_uart` to see what was sent. [uart-r2]
- CAN: `fireEvent.sendCanFrame(can, {id: {standard: n}, data})`, then `runUntilCanFrame`. [can-r1, can-r3]
- Multi-byte `fireEvent.write` to USART2 reached interrupt firmware. In one run a polled echo received nothing, so confirm RX with a minimal echo build first. [uart-r1, uart-r2]

## Reporting
- A build and upload do not verify behaviour. Confirm with suite results or UART output. [button-r3]
- If a download or Bash call is blocked, report the result as unverified. [button-r3, uart-r2]
- Revert diagnostic edits, grep for their markers, and rebuild before the final report. [uart-r1]
