//! Button B1 (PA0) toggles green LED LD4 (PD12) on the STM32F4 Discovery.
//! Debug output over USART2 (PA2/PA3) at 115200 baud.

#![no_main]
#![no_std]

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac,
    prelude::*,
    rcc::Config,
    serial::{self, Serial, Tx},
};

/// Polling period for the button, in milliseconds.
const SAMPLE_MS: u32 = 2;
/// Number of consecutive identical samples required before a level change is
/// accepted (simple software debounce: 5 * 2 ms = 10 ms).
const STABLE_SAMPLES: u8 = 5;

/// Blocking write of a whole byte string to USART2.
fn write_all(tx: &mut Tx<pac::USART2>, msg: &[u8]) {
    for &byte in msg {
        let _ = nb::block!(tx.write(byte));
    }
}

#[entry]
fn main() -> ! {
    let cp = cortex_m::Peripherals::take().unwrap();
    let dp = pac::Peripherals::take().unwrap();

    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 on PA2 (TX) / PA3 (RX) at 115200 baud.
    let tx_pin = gpioa.pa2;
    let rx_pin = gpioa.pa3;
    let serial = Serial::new(
        dp.USART2,
        (tx_pin, rx_pin),
        serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    // Button B1 on PA0: external pull-down, pressed = high on the Discovery board.
    let button = gpioa.pa0.into_pull_down_input();

    // Green LED LD4 on PD12, starts off.
    let mut led = gpiod.pd12.into_push_pull_output();
    led.set_low();

    let mut delay = cp.SYST.delay(&rcc.clocks);

    write_all(&mut tx, b"ready\r\n");

    let mut led_on = false;
    // Last accepted (debounced) button level.
    let mut stable_level = button.is_high();
    // Level currently being observed and how many samples in a row matched it.
    let mut candidate = stable_level;
    let mut count: u8 = STABLE_SAMPLES;

    loop {
        delay.delay_ms(SAMPLE_MS);

        let level = button.is_high();
        if level == candidate {
            if count < STABLE_SAMPLES {
                count += 1;
            }
        } else {
            candidate = level;
            count = 1;
        }

        // A level change is accepted once it has been stable for STABLE_SAMPLES.
        if count == STABLE_SAMPLES && candidate != stable_level {
            stable_level = candidate;

            // One click = press (low -> high). Release is ignored so each click
            // toggles exactly once.
            if stable_level {
                led_on = !led_on;
                if led_on {
                    led.set_high();
                    write_all(&mut tx, b"LED on\r\n");
                } else {
                    led.set_low();
                    write_all(&mut tx, b"LED off\r\n");
                }
            }
        }
    }
}
