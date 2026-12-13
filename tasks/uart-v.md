# Task: a small command shell

Board: `stm32f4_discovery` (STM32F407, STM32F4DISCOVERY board) on Chiplab.

Write firmware that does this:

1. Set up USART2 on PA2/PA3 at 115200 baud and print the line `ready` (ending in `\r\n`) once everything is set up.
2. Then read commands from USART2. Each command is one line ending in `\r\n`. Answer each with one line ending in `\r\n`:
   - `HELLO` -> `HI`
   - `MUL a b` (two decimal numbers up to 1000) -> their product in decimal
   - `SUM h1 h2 ...` (1 to 32 bytes as two-digit hex, separated by spaces) -> the 8-bit sum of those bytes (mod 256) as 2 uppercase hex digits
   - anything else -> `ERR`
3. Commands can arrive back to back, several in one burst.
