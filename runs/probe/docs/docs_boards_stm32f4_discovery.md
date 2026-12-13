# `stm32f4_discovery`

`stm32f4_discovery` simulates the STM32F407 on the STM32F4DISCOVERY board.
Available peripherals: 1 button, 4 LEDs, 5 UARTs and 2 CAN controllers.

## Buttons

- `B1`

Look one up with `simulation.getButton("B1")`.

## LEDs

- `LD3`
- `LD4`
- `LD5`
- `LD6`

Look one up with `simulation.getLed("LD3")`.

## UARTs

- `usart1`
- `usart2`
- `usart3`
- `uart4`
- `uart5`

List the ones to use in `board.uarts`; each is then available as `simulation.getUart("usart1")`.

## CAN controllers

- `can1`
- `can2`

Look one up with `simulation.getCan("can1")`.
