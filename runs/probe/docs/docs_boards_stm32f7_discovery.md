# `stm32f7_discovery`

`stm32f7_discovery` simulates the STM32F746 on the STM32F746G-DISCO board.
Available peripherals: 1 button, 1 LED, 4 UARTs and 1 CAN controller.

## Buttons

- `B1`

Look one up with `simulation.getButton("B1")`.

## LEDs

- `LD1`

Look one up with `simulation.getLed("LD1")`.

## UARTs

- `usart1`
- `usart2`
- `usart3`
- `usart6`

List the ones to use in `board.uarts`; each is then available as `simulation.getUart("usart1")`.

## CAN controllers

- `can1`

Look one up with `simulation.getCan("can1")`.
