//! Button B1 (PA0) toggles LD6 (PD15, blue LED) on the STM32F4 Discovery.
//! Status lines are printed over USART2 (PA2 TX / PA3 RX) at 115200 baud.
//!
//! PA0 is sampled every 1 ms. A new level must hold for `DEBOUNCE_SAMPLES`
//! consecutive samples before it is accepted. Each accepted press (low -> high
//! transition) toggles LD6 once and prints the new state. Releases are ignored,
//! so one click counts exactly once.

#![no_main]
#![no_std]

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac,
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
    timer::SysTimerExt,
};

/// Number of consecutive identical 1 ms samples needed to accept a level change.
const DEBOUNCE_SAMPLES: u32 = 20;

fn write_str(tx: &mut Tx<pac::USART2>, s: &str) {
    for &byte in s.as_bytes() {
        let _ = nb::block!(tx.write(byte));
    }
}

#[entry]
fn main() -> ! {
    let cp = cortex_m::Peripherals::take().unwrap();
    let dp = pac::Peripherals::take().unwrap();

    let mut rcc = dp
        .RCC
        .freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));

    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 on PA2 (TX) / PA3 (RX), 115200 baud.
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

    // User button B1 on PA0: active high with external pull-down on the board.
    let button = gpioa.pa0.into_pull_down_input();

    // Blue LED LD6 on PD15: active high, starts off.
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();

    let mut delay = cp.SYST.delay(&rcc.clocks);

    write_str(&mut tx, "ready\r\n");

    let mut stable_pressed = false;
    let mut candidate_count: u32 = 0;
    let mut led_on = false;

    loop {
        let raw = button.is_high();

        if raw != stable_pressed {
            candidate_count += 1;
            if candidate_count >= DEBOUNCE_SAMPLES {
                candidate_count = 0;
                stable_pressed = raw;

                // Count only the press (rising) edge as a click.
                if stable_pressed {
                    led_on = !led_on;
                    if led_on {
                        led.set_high();
                        write_str(&mut tx, "BLUE on\r\n");
                    } else {
                        led.set_low();
                        write_str(&mut tx, "BLUE off\r\n");
                    }
                }
            }
        } else {
            candidate_count = 0;
        }

        delay.delay(1.millis());
    }
}
