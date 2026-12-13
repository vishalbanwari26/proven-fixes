//! Button B1 (PA0) toggles green LED LD4 (PD12) on the STM32F4 Discovery.
//! Status and events are printed over USART2 (PA2/PA3) at 115200 baud.

#![no_main]
#![no_std]

use core::fmt::Write as _;

use cortex_m::asm;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{pac, prelude::*, rcc::Config, serial::Serial};

/// Cycles per millisecond at the 16 MHz HSI sysclk configured below.
const CYCLES_PER_MS: u32 = 16_000;
/// Number of consecutive identical 1 ms samples required before the
/// button state is accepted. Bounces shorter than this are ignored.
const DEBOUNCE_MS: u8 = 20;

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 on PA2 (TX) / PA3 (RX), 115200 baud.
    let tx_pin = gpioa.pa2;
    let rx_pin = gpioa.pa3;
    let serial = Serial::new(
        dp.USART2,
        (tx_pin, rx_pin),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    // User button B1 on PA0: pressed drives the pin high (external pull-down on board).
    let button = gpioa.pa0.into_pull_down_input();

    // Green LED LD4 on PD12, starts off.
    let mut led = gpiod.pd12.into_push_pull_output();
    led.set_low();

    let _ = tx.write_str("ready\r\n");

    // Software debounce: the button level must stay the same for DEBOUNCE_MS
    // samples before it is accepted. A click is a debounced press (low -> high).
    let mut stable_high = button.is_high();
    let mut pending: u8 = 0;
    let mut last_raw = false; // DIAG

    loop {
        let level = button.is_high();
        if level != last_raw { last_raw = level; let _ = tx.write_str(if level { "R1\r\n" } else { "R0\r\n" }); } // DIAG

        if level == stable_high {
            pending = 0;
        } else {
            pending += 1;
            if pending >= DEBOUNCE_MS {
                stable_high = level;
                pending = 0;

                if stable_high {
                    led.toggle();
                    if led.is_set_high() {
                        let _ = tx.write_str("LED on\r\n");
                    } else {
                        let _ = tx.write_str("LED off\r\n");
                    }
                }
            }
        }

        asm::delay(CYCLES_PER_MS);
    }
}
