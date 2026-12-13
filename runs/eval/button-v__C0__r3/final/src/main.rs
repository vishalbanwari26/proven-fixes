//! Button B1 (PA0) toggles the blue LED LD6 (PD15) on the STM32F4 Discovery.
//! Status is reported over USART2 (PA2 TX / PA3 RX) at 115200 baud.

#![no_main]
#![no_std]

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{pac, prelude::*, rcc::Config, serial::Serial};

/// Number of consecutive 1 ms samples that must agree before the button
/// level is treated as settled (software debounce).
const DEBOUNCE_MS: u32 = 10;

#[entry]
fn main() -> ! {
    let cp = cortex_m::Peripherals::take().unwrap();
    let dp = pac::Peripherals::take().unwrap();

    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let mut delay = cp.SYST.delay(&rcc.clocks);

    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 console on PA2/PA3.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    // User button B1 on PA0: active high on the Discovery board (pull-down, pressed = high).
    let button = gpioa.pa0.into_pull_down_input();

    // Blue LED LD6 on PD15, starts off.
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();

    for &b in b"ready\r\n" {
        let _ = nb::block!(tx.write(b));
    }

    // Debounced rising-edge detection: each settled low -> high transition is one click.
    let mut stable = button.is_high();
    let mut pending = stable;
    let mut stable_count: u32 = 0;

    loop {
        let raw = button.is_high();
        if raw == stable {
            pending = stable;
            stable_count = 0;
        } else {
            if raw != pending {
                pending = raw;
                stable_count = 0;
            }
            stable_count += 1;
            if stable_count >= DEBOUNCE_MS {
                stable = raw;
                stable_count = 0;
                if stable {
                    led.toggle();
                    let msg: &[u8] = if led.is_set_high() {
                        b"BLUE on\r\n"
                    } else {
                        b"BLUE off\r\n"
                    };
                    for &b in msg {
                        let _ = nb::block!(tx.write(b));
                    }
                }
            }
        }
        delay.delay(1.millis());
    }
}
