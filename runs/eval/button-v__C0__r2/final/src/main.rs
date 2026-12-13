//! Button toggles an LED on the STM32F4 Discovery board.
//!
//! - USART2 on PA2/PA3 at 115200 baud; prints `ready\r\n` once set up.
//! - Blue LED LD6 (PD15) starts off.
//! - Each click of the user button B1 (PA0) toggles LD6 and prints
//!   `BLUE on\r\n` or `BLUE off\r\n` to match the new state.
//!
//! The button is active-high on this board (pressed = high, external pull-down),
//! so a click is a rising edge on PA0. The input is polled and debounced so
//! that contact bounce cannot produce extra toggles.

#![no_main]
#![no_std]

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac,
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
};

/// Poll period for the button, in milliseconds.
const POLL_MS: u32 = 2;
/// Number of consecutive identical samples required before a level change is
/// accepted (2 ms * 10 = 20 ms of debounce).
const DEBOUNCE_SAMPLES: u8 = 10;

fn write_bytes(tx: &mut Tx<pac::USART2>, msg: &[u8]) {
    for &byte in msg {
        let _ = nb::block!(tx.write(byte));
    }
}

#[entry]
fn main() -> ! {
    let cp = cortex_m::Peripherals::take().unwrap();
    let dp = pac::Peripherals::take().unwrap();

    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let mut delay = cp.SYST.delay(&rcc.clocks);

    // USART2 on PA2 (TX) / PA3 (RX).
    let gpioa = dp.GPIOA.split(&mut rcc);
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

    // User button B1 on PA0 (active high).
    let button = gpioa.pa0.into_pull_down_input();

    // Blue LED LD6 on PD15, starts off.
    let gpiod = dp.GPIOD.split(&mut rcc);
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();
    let mut led_on = false;

    write_bytes(&mut tx, b"ready\r\n");

    // Debounced edge detection state.
    let mut stable = false; // last accepted button level
    let mut candidate = false; // level currently being observed
    let mut count: u8 = 0; // consecutive samples matching `candidate`

    loop {
        let raw = button.is_high();
        if raw == candidate {
            count = count.saturating_add(1);
        } else {
            candidate = raw;
            count = 1;
        }

        if count >= DEBOUNCE_SAMPLES && candidate != stable {
            stable = candidate;
            if stable {
                // Rising edge = one click.
                led_on = !led_on;
                if led_on {
                    led.set_high();
                    write_bytes(&mut tx, b"BLUE on\r\n");
                } else {
                    led.set_low();
                    write_bytes(&mut tx, b"BLUE off\r\n");
                }
            }
        }

        delay.delay_ms(POLL_MS);
    }
}
