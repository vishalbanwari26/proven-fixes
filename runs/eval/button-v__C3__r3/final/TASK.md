# Task: button toggles an LED

Board: `stm32f4_discovery` (STM32F407, STM32F4DISCOVERY board) on Chiplab.

Write firmware that does this:

1. Set up USART2 on PA2/PA3 at 115200 baud and print the line `ready` (ending in `\r\n`) once everything is set up.
2. The blue LED `LD6` (PD15) starts off.
3. Every time the user button `B1` (PA0) is clicked, toggle `LD6` and print `BLUE on` or `BLUE off` to match its new state.
4. Nothing else changes the LED. Each click counts exactly once.
