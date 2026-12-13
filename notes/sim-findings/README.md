# Two places where the simulated STM32F4DISCOVERY differs from the datasheet

Found while writing reference firmware for the tasks, before any agent ran.
Board model `stm32f4_discovery`, measured on 2026-12-13 with test suites through `run_test_suite`.

## 1. TIM2 counts at about 10 MHz whatever the clock tree says

Firmware: [`tim2-ticks-fw`](tim2-ticks-fw) and `diag/` in the repo root. TIM2 is set up with
stm32f4xx-hal's `counter_us` for a 200 ms update interrupt; each interrupt prints `t N`.
The suite waits for each line in 25 ms steps.

| clock setup | what the HAL programs | expected period | measured period |
|---|---|---|---|
| HSI 16 MHz, no PLL | TIM2 clock 16 MHz | 200 ms | about 325 ms |
| HSE 8 MHz, PLL to 168 MHz | TIM2 clock 84 MHz | 200 ms | about 1700 ms |

Both are what a timer counting at a fixed 10 MHz would give (16/10 x 200 = 320 ms,
84/10 x 200 = 1680 ms). The docs say interrupt timing matches the chip unless the board page says
otherwise, and the board page does not mention timers.

Why it matters for agents: firmware that is correct on silicon fails a timing test here, and the
"fix" that passes the test (scaling the prescaler for 10 MHz) is wrong on the real board. A corpus
that keeps fixes because they passed in simulation would keep this one.
That is why the timer task was dropped from the experiment.

## 2. Bytes that arrive while firmware is busy are lost, without an overrun flag

Firmware: `diag/`. It echoes each received line as hex and counts UART error flags.

- A command sent while the firmware was still printing its previous line arrived without its
  first byte (`49 4E 47 0D 0A` for `PING\r\n`) or not at all. The error counter stayed at 0.
- On silicon the receive register keeps the first unread byte and sets ORE, so a polling loop
  loses the later bytes and can see that it did.
- Interrupt-driven receive with a ring buffer passed every test, including three commands
  in one burst. So the shell task keeps its burst test: it asks for something silicon needs too.
