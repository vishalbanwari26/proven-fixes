//! Button B1 (PA0) toggles green LED LD4 (PD12); status is printed over
//! USART2 (PA2/PA3) at 115200 baud.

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

/// The button must read the same level for this many consecutive 1 ms
/// samples before a change is accepted. Filters contact bounce so that each
/// physical click is counted exactly once.
const DEBOUNCE_MS: u8 = 10;

fn send(tx: &mut Tx<pac::USART2>, msg: &[u8]) {
    for &byte in msg {
        let _ = nb::block!(tx.write(byte));
    }
}

#[entry]
fn main() -> ! {
    let cp = cortex_m::Peripherals::take().unwrap();
    let dp = pac::Peripherals::take().unwrap();

    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let clocks = rcc.clocks;
    let mut delay = cp.SYST.delay(&clocks);

    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 on PA2 (TX) / PA3 (RX).
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    // B1 is active high on the Discovery board (pressed = VDD on PA0).
    let button = gpioa.pa0.into_pull_down_input();

    // LD4 on PD12, starts off.
    let mut led = gpiod.pd12.into_push_pull_output();
    led.set_low();
    let mut led_on = false;

    // Take the button level at boot as the baseline, so a button already
    // held down at reset is not counted as a click.
    let mut stable = button.is_high();
    let mut candidate = stable;
    let mut count: u8 = 0;

    send(&mut tx, b"ready\r\n");

    loop {
        delay.delay_ms(1u32);

        let sample = button.is_high();
        if sample == candidate {
            if count < DEBOUNCE_MS {
                count += 1;
            }
        } else {
            candidate = sample;
            count = 1;
        }

        if count >= DEBOUNCE_MS && candidate != stable {
            stable = candidate;
            // A click is the press (rising edge) only; release does nothing.
            if stable {
                led_on = !led_on;
                if led_on {
                    led.set_high();
                    send(&mut tx, b"LED on\r\n");
                } else {
                    led.set_low();
                    send(&mut tx, b"LED off\r\n");
                }
            }
        }
    }
}
