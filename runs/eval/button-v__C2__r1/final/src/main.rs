//! Button B1 (PA0) toggles LD6 (PD15, blue) on the STM32F4 Discovery.
//! Status lines go out over USART2 (PA2 TX / PA3 RX) at 115200 baud.
//!
//! Each click is one rising edge on PA0. The EXTI0 interrupt only counts
//! edges in an atomic; the main loop drains the count and toggles the LED
//! once per counted edge, printing the new state each time.

#![no_main]
#![no_std]

use core::sync::atomic::{AtomicU32, Ordering};

use cortex_m::peripheral::NVIC;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    gpio::{Edge, ExtiPin, PinState},
    pac::{self, interrupt},
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
    syscfg::SysCfgExt,
};

/// Number of rising edges on PA0 not yet handled by the main loop.
static CLICKS: AtomicU32 = AtomicU32::new(0);

#[entry]
fn main() -> ! {
    let mut dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));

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

    // LD6 (PD15) starts off.
    let mut led = gpiod.pd15.into_push_pull_output_in_state(PinState::Low);

    // B1 (PA0): input with external pull-down on the Discovery board,
    // interrupt on the rising edge (press).
    let mut syscfg = dp.SYSCFG.constrain(&mut rcc);
    let mut button = gpioa.pa0.into_pull_down_input();
    button.make_interrupt_source(&mut syscfg);
    button.trigger_on_edge(&mut dp.EXTI, Edge::Rising);
    button.enable_interrupt(&mut dp.EXTI);

    // Everything is set up: unmask the button interrupt, then announce.
    unsafe { NVIC::unmask(pac::Interrupt::EXTI0) };
    write_str(&mut tx, "ready\r\n");

    let mut led_on = false;
    loop {
        // Take all clicks counted so far; each one toggles the LED once.
        let pending = CLICKS.swap(0, Ordering::AcqRel);
        for _ in 0..pending {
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
}

#[interrupt]
fn EXTI0() {
    CLICKS.fetch_add(1, Ordering::AcqRel);
    // Clear pending bit for line 0 (PR is write-1-to-clear).
    unsafe { (*pac::EXTI::ptr()).pr().write(|w| w.bits(1 << 0)) };
}

fn write_str(tx: &mut Tx<pac::USART2>, s: &str) {
    for &byte in s.as_bytes() {
        let _ = nb::block!(tx.write(byte));
    }
}
