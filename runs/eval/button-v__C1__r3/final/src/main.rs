//! Button B1 (PA0) toggles the blue LED LD6 (PD15) on the STM32F4 Discovery.
//! Status lines go out on USART2 (PA2 TX / PA3 RX) at 115200 baud.

#![no_main]
#![no_std]

use cortex_m::delay::Delay;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{pac, prelude::*, rcc::Config, serial::Serial};

/// System clock configured below (HSI, 16 MHz). Used for the 1 ms poll delay.
const SYSCLK_HZ: u32 = 16_000_000;
/// Number of consecutive 1 ms samples a new button level must hold before it is accepted.
const DEBOUNCE_MS: u8 = 20;

/// Write every byte of a byte string to the USART, blocking until each is queued.
macro_rules! send {
    ($tx:expr, $bytes:expr) => {
        for &b in $bytes {
            let _ = nb::block!($tx.write(b));
        }
    };
}

#[entry]
fn main() -> ! {
    let cp = cortex_m::Peripherals::take().unwrap();
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2: PA2 = TX, PA3 = RX, 115200 baud.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _) = serial.split();

    // B1 user button on PA0: pressed = high.
    let button = gpioa.pa0.into_pull_down_input();

    // LD6 blue LED on PD15: active high, starts off.
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();
    let mut led_on = false;

    send!(tx, b"ready\r\n");

    let mut delay = Delay::new(cp.SYST, SYSCLK_HZ);

    // Debounce state: `stable` is the accepted level, `pending` is the latest
    // raw sample, and `count` is how many consecutive samples have matched `pending`.
    let mut stable = false;
    let mut pending = false;
    let mut count: u8 = 0;

    loop {
        let raw = button.is_high();

        if raw == pending {
            if count < DEBOUNCE_MS {
                count += 1;
                // Level has just been held for the full debounce window.
                if count == DEBOUNCE_MS && pending != stable {
                    stable = pending;
                    // Count only the press (low -> high) as a click.
                    if stable {
                        led_on = !led_on;
                        if led_on {
                            led.set_high();
                            send!(tx, b"BLUE on\r\n");
                        } else {
                            led.set_low();
                            send!(tx, b"BLUE off\r\n");
                        }
                    }
                }
            }
        } else {
            pending = raw;
            count = 0;
        }

        delay.delay_ms(1);
    }
}
