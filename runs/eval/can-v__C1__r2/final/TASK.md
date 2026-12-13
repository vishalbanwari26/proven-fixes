# Task: a CAN responder

Board: `stm32f4_discovery` (STM32F407, STM32F4DISCOVERY board) on Chiplab.

Write firmware that does this:

1. Set up USART2 on PA2/PA3 at 115200 baud.
2. Set up CAN1 on PD0 (RX) / PD1 (TX) at 500 kbit/s, ready to receive.
3. Print the line `ready` (ending in `\r\n`) on USART2 once everything is set up.
4. When a data frame with the standard (11-bit) id `0x300` arrives, answer on CAN1 with a data frame with standard id `0x301` carrying two bytes: the number of data bytes received, then the sum of those bytes modulo 256. Frames carry 1 to 8 bytes.
5. Ignore every other frame, including frames with an extended (29-bit) id.
6. Frames can arrive back to back; answer each one, in order.
