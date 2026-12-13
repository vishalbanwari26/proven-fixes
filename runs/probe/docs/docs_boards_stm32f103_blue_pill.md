# `stm32f103_blue_pill`

`stm32f103_blue_pill` simulates the STM32F103 on the Blue Pill board.
Available peripherals: 1 LED and 5 UARTs.

## Buttons

None simulated.

## LEDs

- `D2`

Look one up with `simulation.getLed("D2")`.

## UARTs

- `usart1`
- `usart2`
- `usart3`
- `usart4`
- `usart5`

List the ones to use in `board.uarts`; each is then available as `simulation.getUart("usart1")`.

## CAN controllers

None simulated.
