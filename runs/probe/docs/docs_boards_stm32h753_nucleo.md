# `stm32h753_nucleo`

`stm32h753_nucleo` simulates the STM32H753 on the NUCLEO-H753ZI board.
Available peripherals: 1 button, 3 LEDs and 9 UARTs.

## Notes

- FDCAN is not simulated.

## Buttons

- `B1`

Look one up with `simulation.getButton("B1")`.

## LEDs

- `LD1`
- `LD2`
- `LD3`

Look one up with `simulation.getLed("LD1")`.

## UARTs

- `usart1`
- `usart2`
- `usart3`
- `uart4`
- `uart5`
- `usart6`
- `uart7`
- `uart8`
- `lpuart1`

List the ones to use in `board.uarts`; each is then available as `simulation.getUart("usart1")`.

## CAN controllers

None simulated.
