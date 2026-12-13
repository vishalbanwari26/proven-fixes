# `stm32l073_nucleo`

`stm32l073_nucleo` simulates the STM32L073 on the NUCLEO-L073RZ board.
Available peripherals: 1 button, 1 LED and 5 UARTs.

## Notes

- The simulation runs an STM32L072, which matches the STM32L073 except for the LCD driver; the LCD is not simulated.

## Buttons

- `B1`

Look one up with `simulation.getButton("B1")`.

## LEDs

- `LD2`

Look one up with `simulation.getLed("LD2")`.

## UARTs

- `usart1`
- `usart2`
- `usart4`
- `usart5`
- `lpuart1`

List the ones to use in `board.uarts`; each is then available as `simulation.getUart("usart1")`.

## CAN controllers

None simulated.
