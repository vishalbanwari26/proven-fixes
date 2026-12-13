//! Button toggles LD4 on the STM32F4 Discovery board.
//!
//! - USART2 on PA2 (TX) / PA3 (RX) at 115200 baud, prints `ready` once set up.
//! - LD4 (green, PD12) starts off.
//! - Each click of the user button B1 (PA0, active high) toggles LD4 and prints
//!   `LED on` or `LED off` to match the new state. Each click counts once: the
//!   button is sampled and debounced, and only the press (not the release) acts.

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

/// SYSCLK in Hz (HSI 16 MHz, set below).
const SYSCLK_HZ: u32 = 16_000_000;
/// Sampling period for the button, in CPU cycles (1 ms at 16 MHz).
const SAMPLE_CYCLES: u32 = SYSCLK_HZ / 1_000;
/// Number of consecutive identical samples needed before a level is accepted.
const DEBOUNCE_SAMPLES: u8 = 3;

/// Blocking write of a byte slice over USART2 TX.
fn write_str(tx: &mut Tx<pac::USART2>, s: &[u8]) {
    for &b in s {
        let _ = nb::block!(tx.write(b));
    }
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();

    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));

    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 on PA2/PA3.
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

    // User button B1 on PA0: active high on the Discovery board.
    let button = gpioa.pa0.into_pull_down_input();

    // Green LED LD4 on PD12, starts off.
    let mut led = gpiod.pd12.into_push_pull_output();
    led.set_low();

    write_str(&mut tx, b"ready\r\n");

    // Debounced button state tracking.
    let mut pressed = false; // last accepted (stable) level
    let mut last_raw = button.is_high();
    let mut streak: u8 = 0;

    loop {
        let raw = button.is_high();
        if raw == last_raw {
            if streak < DEBOUNCE_SAMPLES {
                streak += 1;
            }
        } else {
            last_raw = raw;
            streak = 1;
        }

        if streak >= DEBOUNCE_SAMPLES && raw != pressed {
            pressed = raw;
            if pressed {
                // Rising edge of a stable press: one click.
                led.toggle();
                if led.is_set_high() {
                    write_str(&mut tx, b"LED on\r\n");
                } else {
                    write_str(&mut tx, b"LED off\r\n");
                }
            }
        }

        cortex_m::asm::delay(SAMPLE_CYCLES);
    }
}
