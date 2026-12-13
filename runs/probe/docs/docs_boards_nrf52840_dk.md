# `nrf52840_dk`

`nrf52840_dk` simulates the nRF52840 on the nRF52840 DK board.
Available peripherals: 4 buttons, 4 LEDs and 2 UARTs.

## Buttons

- `sw0`
- `sw1`
- `sw2`
- `sw3`

Look one up with `simulation.getButton("sw0")`.

## LEDs

- `led0`
- `led1`
- `led2`
- `led3`

Look one up with `simulation.getLed("led0")`.

## UARTs

- `uart0`
- `uart1`

List the ones to use in `board.uarts`; each is then available as `simulation.getUart("uart0")`.

## CAN controllers

None simulated.
