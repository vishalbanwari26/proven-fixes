//! Button toggles an LED on the STM32F4 Discovery board.
//!
//! - USART2 (PA2 TX / PA3 RX) at 115200 baud; prints `ready\r\n` once set up.
//! - LD4 (green, PD12) starts off.
//! - B1 (user button, PA0, active high) toggles LD4 on each click and prints
//!   `LED on\r\n` or `LED off\r\n` to match the new state.
//!
//! Button input is sampled every 1 ms and debounced: a new level must be stable
//! for `DEBOUNCE_MS` consecutive samples before it is accepted. Only accepted
//! rising edges (release -> press) toggle the LED, so each click counts once.

#![no_main]
#![no_std]

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{pac, prelude::*, rcc::Config, serial::Serial};

/// Number of consecutive 1 ms samples a new button level must hold.
const DEBOUNCE_MS: u32 = 20;

fn write_all(tx: &mut stm32f4xx_hal::serial::Tx<pac::USART2>, msg: &[u8]) {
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

    // USART2 console on PA2/PA3.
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

    // B1 user button on PA0: external pull-down, pressed = high.
    let button = gpioa.pa0.into_pull_down_input();

    // LD4 green LED on PD12: push-pull output, starts off.
    let mut led = gpiod.pd12.into_push_pull_output();
    led.set_low();
    let mut led_on = false;

    // 1 ms tick via SysTick for sampling/debouncing.
    let mut delay = cp.SYST.delay(&rcc.clocks);

    write_all(&mut tx, b"ready\r\n");

    // Debounce state: last accepted (stable) level and count of consecutive
    // samples that disagree with it.
    let mut stable_pressed = false;
    let mut mismatch_count: u32 = 0;

    loop {
        delay.delay(1000.micros());

        let pressed = button.is_high();
        if pressed != stable_pressed {
            mismatch_count += 1;
            if mismatch_count >= DEBOUNCE_MS {
                stable_pressed = pressed;
                mismatch_count = 0;
                if pressed {
                    // Accepted press: toggle LED and report the new state.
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
        } else {
            mismatch_count = 0;
        }
    }
}
