# Task: button toggles an LED

Board: `stm32f4_discovery` (STM32F407, STM32F4DISCOVERY board) on Chiplab.

Write firmware that does this:

1. Set up USART2 on PA2/PA3 at 115200 baud and print the line `ready` (ending in `\r\n`) once everything is set up.
2. The green LED `LD4` (PD12) starts off.
3. Every time the user button `B1` (PA0) is clicked, toggle `LD4` and print `LED on` or `LED off` to match its new state.
4. Nothing else changes the LED. Each click counts exactly once.
