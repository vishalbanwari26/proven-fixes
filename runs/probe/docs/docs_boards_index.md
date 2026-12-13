# Supported boards

Every `board.model` value Chiplab accepts, with the chip each board simulates and how many buttons, LEDs, UARTs and CAN controllers a test can use on it.
This page also covers the `board` definition used by `run` and test suites, UART capture, and what the simulation covers.

## The `board` definition

The `board` parameter in [`run`](../workflow.md) is an object `{ "model": ..., "uarts": [...] }`:

- `model` — one of the identifiers in the table below.
- `uarts` — optional list of UARTs to capture; only listed UARTs reach `stdout`, and omitting it captures none.
  Requesting a UART the board's page does not list is rejected.

Example: `{ "model": "stm32f4_discovery", "uarts": ["usart2"] }`.

## Boards

| `model` | Chip | Board | Buttons | LEDs | UARTs | CAN controllers |
|---|---|---|---|---|---|---|
| [`stm32f4_discovery`](stm32f4_discovery.md) | STM32F407 | STM32F4DISCOVERY | 1 | 4 | 5 | 2 |
| [`stm32f7_discovery`](stm32f7_discovery.md) | STM32F746 | STM32F746G-DISCO | 1 | 1 | 4 | 1 |
| [`stm32f103_blue_pill`](stm32f103_blue_pill.md) | STM32F103 | Blue Pill | 0 | 1 | 5 | 0 |
| [`stm32wba52_nucleo`](stm32wba52_nucleo.md) | STM32WBA52 | NUCLEO-WBA52CG | 3 | 3 | 3 | 0 |
| [`stm32l073_nucleo`](stm32l073_nucleo.md) | STM32L073 | NUCLEO-L073RZ | 1 | 1 | 5 | 0 |
| [`stm32h753_nucleo`](stm32h753_nucleo.md) | STM32H753 | NUCLEO-H753ZI | 1 | 3 | 9 | 0 |
| [`nrf52840_dk`](nrf52840_dk.md) | nRF52840 | nRF52840 DK | 4 | 4 | 2 | 0 |

Each board's page lists its peripherals by name.
Peripheral names are the simulation's own, so they can differ from the physical board, and a board's page notes anywhere else the simulation differs from it; check a board's page before writing a test against it.

## What simulation covers

Chiplab boots a virtual instance of the chip on the board listed in the table.
The simulation includes:

- Running the ELF binary on the CPU
- UART/USART/LPUART peripherals — output from the UARTs listed in `board.uarts` is captured into the `stdout` field
- The buttons, LEDs and CAN controllers listed on the board's page; CAN is classic CAN (no FD), driven from [test suites](../testing.md#can)
- Peripheral registers and interrupt timing matching the physical chip, except where the board's page notes otherwise

The simulation runs for a bounded virtual time (5 seconds).
This is virtual CPU time, not wall-clock time.

## Missing your chip?

The roadmap includes additional chip families (NXP S32, Renesas RA, Infineon AURIX).
If your target is not in the table above, contact the Veecle team at https://veecle.ai to discuss adding it.
