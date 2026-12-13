//! Button toggles an LED on the STM32F4 Discovery.
//!
//! - USART2 on PA2 (TX) / PA3 (RX) at 115200 baud, prints `ready` once set up.
//! - LD4 (green, PD12) starts off.
//! - Each click of the user button B1 (PA0, active high) toggles LD4 and prints
//!   `LED on` or `LED off` to match the new state.
//!
//! Clicks are detected by polling PA0 with a simple time-based debounce, so
//! that one physical click counts exactly once (both on press and on release).

#![no_main]
#![no_std]

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{pac, prelude::*, rcc::Config, serial::{Serial, Tx}};

/// Debounce time in microseconds.
const DEBOUNCE_US: u32 = 20_000;

/// SYSCLK in Hz (HSI 16 MHz, see `main`).
const SYSCLK_HZ: u32 = 16_000_000;

/// Write a string byte-by-byte over the blocking USART2 transmitter.
fn write_str(tx: &mut Tx<pac::USART2>, s: &str) {
    for &byte in s.as_bytes() {
        let _ = nb::block!(tx.write(byte));
    }
}

/// Busy-wait for approximately `us` microseconds.
fn delay_us(us: u32) {
    // One loop iteration is about 1 cycle when using cortex_m::asm::delay.
    let cycles = (SYSCLK_HZ / 1_000_000) * us;
    cortex_m::asm::delay(cycles);
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(SYSCLK_HZ.Hz()));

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

    write_str(&mut tx, "ready\r\n");

    let mut led_on = false;
    let mut pressed = false;
    loop {
        if !pressed {
            if button.is_high() {
                // Confirm it is a real press, not a bounce.
                delay_us(DEBOUNCE_US);
                if button.is_high() {
                    pressed = true;
                    led_on = !led_on;
                    led.toggle();
                    if led_on {
                        write_str(&mut tx, "LED on\r\n");
                    } else {
                        write_str(&mut tx, "LED off\r\n");
                    }
                }
            }
        } else if !button.is_high() {
            // Confirm the release, so the next press is counted once.
            delay_us(DEBOUNCE_US);
            if !button.is_high() {
                pressed = false;
            }
        }
    }
}
