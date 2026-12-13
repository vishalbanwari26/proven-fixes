# `stm32wba52_nucleo`

`stm32wba52_nucleo` simulates the STM32WBA52 on the NUCLEO-WBA52CG board.
Available peripherals: 3 buttons, 3 LEDs and 3 UARTs.

## Buttons

- `UserButton1`
- `UserButton2`
- `UserButton3`

Look one up with `simulation.getButton("UserButton1")`.

## LEDs

- `BlueLED`
- `GreenLED`
- `RedLED`

Look one up with `simulation.getLed("BlueLED")`.

## UARTs

- `usart1`
- `usart2`
- `lpuart1`

List the ones to use in `board.uarts`; each is then available as `simulation.getUart("usart1")`.

## CAN controllers

None simulated.
