//! Button-toggled blue LED on the STM32F4 Discovery.
//!
//! - USART2 on PA2 (TX) / PA3 (RX) at 115200 baud. Prints `ready\r\n` once set up.
//! - LD6 (blue LED, PD15) starts off.
//! - Each click of the user button B1 (PA0, active high) toggles LD6 and prints
//!   `BLUE on\r\n` or `BLUE off\r\n` to match the new state.
//!
//! Clicks are debounced: a press only counts after the pin has stayed high for
//! `DEBOUNCE_MS`, and the next press is only accepted after the button has stayed
//! low for `DEBOUNCE_MS`, so contact bounce never produces extra toggles.

#![no_main]
#![no_std]

use cortex_m::peripheral::Peripherals as CorePeripherals;
use cortex_m_rt::entry;
use nb::block;
use panic_halt as _;
use stm32f4xx_hal::{
    pac,
    prelude::*,
    rcc::Config,
    serial::{self, Serial, Tx},
};

const DEBOUNCE_MS: u32 = 20;

/// Blocking write of a byte slice to USART2.
fn send(tx: &mut Tx<pac::USART2>, text: &[u8]) {
    for &byte in text {
        let _ = block!(tx.write(byte));
    }
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let cp = CorePeripherals::take().unwrap();

    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));

    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // B1 user button: pressed drives PA0 high on the Discovery board.
    let button = gpioa.pa0.into_pull_down_input();

    // LD6 blue LED on PD15, starts off.
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();

    let mut delay = cp.SYST.delay(&rcc.clocks);

    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    send(&mut tx, b"ready\r\n");

    let mut on = false;
    loop {
        if button.is_high() {
            // Press candidate: confirm it is stable before counting it.
            delay.delay_ms(DEBOUNCE_MS);
            if button.is_high() {
                on = !on;
                if on {
                    led.set_high();
                    send(&mut tx, b"BLUE on\r\n");
                } else {
                    led.set_low();
                    send(&mut tx, b"BLUE off\r\n");
                }

                // Wait for release, then for the release to be stable,
                // so bounce on release cannot start another click.
                loop {
                    while button.is_high() {}
                    delay.delay_ms(DEBOUNCE_MS);
                    if button.is_low() {
                        break;
                    }
                }
            }
        }
    }
}
