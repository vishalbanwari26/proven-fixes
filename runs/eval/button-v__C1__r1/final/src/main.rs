//! Button toggles the blue LED (LD6, PD15) on the STM32F4 Discovery.
//!
//! - USART2 on PA2 (TX) / PA3 (RX) at 115200 baud; prints `ready` once set up.
//! - User button B1 on PA0 (active high). Each debounced press toggles LD6 and
//!   prints `BLUE on` or `BLUE off` to match the new state.
//! - Debouncing uses SysTick polled at 1 ms; a new level must stay stable for
//!   20 ms before it is accepted. Only a stable low->high transition counts.

#![no_main]
#![no_std]

use core::fmt::Write;

use cortex_m::peripheral::{syst::SystClkSource, Peripherals as CorePeripherals};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac,
    prelude::*,
    rcc::Config,
    serial::{config::Config as SerialConfig, Serial},
};

/// SYSCLK is set to 16 MHz (HSI) below.
const SYSCLK_HZ: u32 = 16_000_000;
/// SysTick reload value for a 1 ms period.
const SYST_RELOAD_1MS: u32 = SYSCLK_HZ / 1000 - 1;
/// Number of consecutive 1 ms samples a new level must hold before acceptance.
const DEBOUNCE_MS: u32 = 20;

#[entry]
fn main() -> ! {
    let mut cp = CorePeripherals::take().unwrap();
    let dp = pac::Peripherals::take().unwrap();

    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 on PA2/PA3 at 115200 baud.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        SerialConfig::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    // B1 on PA0: active high, pressed = 1.
    let button = gpioa.pa0.into_pull_down_input();

    // LD6 (blue) on PD15: starts off.
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();
    let mut led_on = false;

    // SysTick: 1 ms period from the 16 MHz core clock, polled (no interrupt).
    cp.SYST.set_clock_source(SystClkSource::Core);
    cp.SYST.set_reload(SYST_RELOAD_1MS);
    cp.SYST.clear_current();
    cp.SYST.enable_counter();

    let _ = write!(tx, "ready\r\n");

    // Debounce state: last accepted level and how long a differing level has persisted.
    let mut stable_pressed = false;
    let mut mismatch_ms: u32 = 0;

    loop {
        while !cp.SYST.has_wrapped() {}

        let pressed = button.is_high();

        if pressed == stable_pressed {
            mismatch_ms = 0;
        } else {
            mismatch_ms += 1;
            if mismatch_ms >= DEBOUNCE_MS {
                mismatch_ms = 0;
                stable_pressed = pressed;

                // Count only the stable low->high transition (press), once per click.
                if stable_pressed {
                    led_on = !led_on;
                    if led_on {
                        led.set_high();
                        let _ = write!(tx, "BLUE on\r\n");
                    } else {
                        led.set_low();
                        let _ = write!(tx, "BLUE off\r\n");
                    }
                }
            }
        }
    }
}
