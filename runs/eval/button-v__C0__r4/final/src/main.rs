//! Button B1 (PA0) toggles the blue LED LD6 (PD15).
//! Status is printed over USART2 (PA2 TX / PA3 RX) at 115200 baud.
//!
//! Board: STM32F4DISCOVERY. B1 is active-high (pressed = high, external pull-down),
//! LD6 is active-high (high = on).

#![no_main]
#![no_std]

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{pac, prelude::*, rcc::Config, serial::{Serial, Tx}};

/// Stable-state sampling period.
const POLL_US: u32 = 5_000;
/// A new button level must hold for this long before it is accepted (debounce).
const DEBOUNCE_US: u32 = 20_000;

#[entry]
fn main() -> ! {
    let cp = cortex_m::Peripherals::take().unwrap();
    let dp = pac::Peripherals::take().unwrap();

    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let mut delay = cp.SYST.delay(&rcc.clocks);

    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 on PA2 (TX) / PA3 (RX), 115200 8N1.
    let tx = gpioa.pa2;
    let rx = gpioa.pa3;
    let serial = Serial::new(
        dp.USART2,
        (tx, rx),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _) = serial.split();

    // User button B1 on PA0.
    let button = gpioa.pa0.into_pull_down_input();

    // Blue LED LD6 on PD15, starts off.
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();

    write_str(&mut tx, "ready\r\n");

    // `stable` is the debounced button level; a press is a rising edge of it.
    let mut stable = false;
    loop {
        delay.delay(POLL_US.micros());

        let now = button.is_high();
        if now != stable {
            // Candidate change: confirm it still holds after the debounce time.
            delay.delay(DEBOUNCE_US.micros());
            if button.is_high() == now {
                stable = now;
                if now {
                    // Press accepted: toggle the LED once and report its new state.
                    led.toggle();
                    if led.is_set_high() {
                        write_str(&mut tx, "BLUE on\r\n");
                    } else {
                        write_str(&mut tx, "BLUE off\r\n");
                    }
                }
            }
        }
    }
}

fn write_str(tx: &mut Tx<pac::USART2>, s: &str) {
    for &byte in s.as_bytes() {
        let _ = nb::block!(tx.write(byte));
    }
}
