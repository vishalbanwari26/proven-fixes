//! Button toggles an LED on the STM32F4 Discovery.
//!
//! - USART2 on PA2 (TX) / PA3 (RX) at 115200 baud. Prints `ready\r\n` once set up.
//! - Green LED LD4 on PD12 starts off.
//! - Each click of the user button B1 on PA0 toggles LD4 and prints
//!   `LED on\r\n` or `LED off\r\n` to match the new state.
//!
//! The button is polled, with a software debounce so that each physical click
//! is counted exactly once.

#![no_main]
#![no_std]

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{pac, prelude::*, rcc::Config, serial::Serial};

/// How long the button must hold a level before it is accepted, in ms.
const DEBOUNCE_MS: u32 = 20;

#[entry]
fn main() -> ! {
    let cp = cortex_m::Peripherals::take().unwrap();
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
    let (mut tx, _) = serial.split();

    // User button B1 on PA0. It is active high (pressed = high) on the Discovery board,
    // which has an external pull-down.
    let button = gpioa.pa0.into_pull_down_input();

    // Green LED LD4 on PD12, starts off.
    let mut led = gpiod.pd12.into_push_pull_output();
    led.set_low();

    let mut delay = cp.SYST.delay(&rcc.clocks);

    let mut put = |s: &[u8]| {
        for &b in s {
            let _ = nb::block!(tx.write(b));
        }
    };

    put(b"ready\r\n");

    let mut led_on = false;
    // Last accepted (debounced) level of the button. It starts released.
    let mut stable = false;

    loop {
        let raw = button.is_high();
        if raw != stable {
            // Wait for the level to settle, then accept it only if it is unchanged.
            delay.delay_ms(DEBOUNCE_MS);
            if button.is_high() == raw {
                stable = raw;
                if raw {
                    // Rising edge: a click. Count it once and toggle the LED.
                    led_on = !led_on;
                    if led_on {
                        led.set_high();
                        put(b"LED on\r\n");
                    } else {
                        led.set_low();
                        put(b"LED off\r\n");
                    }
                }
            }
        }
    }
}
