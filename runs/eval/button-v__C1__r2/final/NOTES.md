# NOTES.md: STM32F407 Discovery on Chiplab (stm32f4xx-hal 0.23, no_std)

## Skeleton and clocks
- Use `#![no_std]`, `#![no_main]`, `#[entry]` from cortex-m-rt, and `panic-halt`.
- `use stm32f4xx_hal::prelude::*;` gives `.MHz()`, `.bps()`, and `.constrain()`.
- Configure clocks with `dp.RCC.constrain().cfgr...freeze()`, then read `clocks.pclk1()` and `clocks.pclk2()` instead of hardcoding frequencies.
- The HAL enables peripheral clocks when you construct a peripheral.
- Verify each HAL signature against the 0.23 source or examples. The APIs below are from memory.

## USART2 (PA2 TX, PA3 RX, AF7)
- `Serial::new(dp.USART2, (pa2, pa3), Config::default().baudrate(115200.bps()), &clocks)`, with pins from `into_alternate::<7>()`.
- `writeln!` emits only `\n`. Use `write!(tx, "ready\r\n")` for every line.
- STM32F4 USART has no FIFO. A byte not read before the next one arrives sets ORE (overrun) and is lost. One 10-byte line takes about 0.9 ms at 115200. Blocking TX writes during a burst can cause overruns.
- Fix: enable the RXNE interrupt (`serial.listen(Event::RxNotEmpty)`), unmask `Interrupt::USART2` with `NVIC::unmask`, and push bytes into a static ring buffer. Handle lines in the main loop.

## Task 1: button and LED
- LD4 is PD12 (green, active high). Use `into_push_pull_output()` and call `set_low()` before printing `ready`.
- B1 is PA0 (active high, pressed = 1). Use `into_pull_down_input()`.
- Count presses on edges: store the last stable level and toggle on a low→high transition only.
- Debounce by accepting a new level only after it has been stable for about 20 ms (SysTick or a timer tick).
- Print `LED on` or `LED off` after each toggle.

## Task 2: command shell
- Line buffer of at least 128 bytes. A 32-byte CRC line is about 100 characters.
- Strip `\r`, process every complete line, and handle several lines per burst.
- Strictly validate: reject wrong token counts, empty fields, non-digits, values over 1000000, odd-length hex, more than 32 or zero bytes, and unknown commands. Reply `ERR` to each.
- If a line overflows the buffer, discard bytes up to the next `\n` and reply `ERR`.
- ADD: sum in `u32`. The maximum is 2000000.
- CRC-16/MODBUS: init `0xFFFF`, reflected polynomial `0xA001`, no final XOR. Check value: `"123456789"` gives `0x4B37`. Print the 16-bit value with `{:04X}`, not byte-swapped.

## Task 3: CAN responder
- Construct with `Can::new(dp.CAN1, (pd1_tx, pd0_rx))`, both pins on AF9. Wrap it in the bxcan builder.
- Bit timing register: `BTR = ((sjw-1)<<24) | ((ts2-1)<<20) | ((ts1-1)<<16) | (brp-1)`.
  - PCLK1 = 16 MHz: brp=1, ts1=13, ts2=2 (16 tq). BTR = `0x001C_0000`.
  - PCLK1 = 42 MHz (168 MHz sysclk): brp=6, ts1=10, ts2=3, sjw=1 (14 tq). BTR = `0x0029_0005`.
  - Check that `pclk1 / (brp × 500000)` equals the total tq count.
- Keep loopback and silent modes off. Set bit timing before enabling.
- Use one filter bank with an accept-all mask. In software, accept only `Id::Standard(0x100)` data frames and ignore everything else, including extended IDs and remote frames.
- Reply with `StandardId::new(0x101)`, reversed data, and `nb::block!(can.transmit(&frame))`.
- The RX FIFO holds 3 frames. Read promptly, and answer each frame in order.
- Print `ready` only after CAN is enabled and USART is configured.

## General
- Print nothing on USART except the required lines. No debug output.
- Build with `cargo build --release --target thumbv7m-none-eabi` and fix all warnings.
- Test the CRC and ADD parsers on the host where possible, or verify them by reading.
