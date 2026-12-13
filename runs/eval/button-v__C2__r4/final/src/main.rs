//! Button B1 (PA0) toggles the blue LED LD6 (PD15).
//! Status and events are printed over USART2 (PA2/PA3) at 115200 baud.
//!
//! - The EXTI0 interrupt fires on each rising edge of B1 and increments a
//!   counter. It does no other work.
//! - The main loop takes the pending click count and, for each click, toggles
//!   LD6 and prints `BLUE on` or `BLUE off` to match the new state.

#![no_main]
#![no_std]

use core::sync::atomic::{AtomicU32, Ordering};

use cortex_m::peripheral::NVIC;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    gpio::{Edge, ExtiPin},
    pac::{self, interrupt},
    prelude::*,
    rcc::Config,
    serial::{self, Serial, Tx},
    syscfg::SysCfgExt,
};

/// Rising edges of B1 seen by the ISR and not yet handled by the main loop.
static PENDING_CLICKS: AtomicU32 = AtomicU32::new(0);

#[interrupt]
fn EXTI0() {
    // Clear the pending bit for line 0 (write-1-to-clear), then count the click.
    unsafe { (*pac::EXTI::ptr()).pr().write(|w| w.bits(1 << 0)) };
    PENDING_CLICKS.fetch_add(1, Ordering::AcqRel);
}

fn put(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    for &b in bytes {
        let _ = nb::block!(tx.write(b));
    }
}

#[entry]
fn main() -> ! {
    let mut dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));

    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 on PA2 (TX) / PA3 (RX) at 115200 baud.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    // LD6 (PD15) starts off.
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();

    // B1 (PA0): rising edge (press) on EXTI line 0.
    let mut button = gpioa.pa0.into_pull_down_input();
    let mut syscfg = dp.SYSCFG.constrain(&mut rcc);
    button.make_interrupt_source(&mut syscfg);
    button.trigger_on_edge(&mut dp.EXTI, Edge::Rising);
    button.enable_interrupt(&mut dp.EXTI);
    button.clear_interrupt_pending_bit();

    unsafe { NVIC::unmask(pac::Interrupt::EXTI0) };

    put(&mut tx, b"ready\r\n");

    let mut on = false;
    loop {
        let clicks = PENDING_CLICKS.swap(0, Ordering::AcqRel);
        for _ in 0..clicks {
            on = !on;
            if on {
                led.set_high();
                put(&mut tx, b"BLUE on\r\n");
            } else {
                led.set_low();
                put(&mut tx, b"BLUE off\r\n");
            }
        }
    }
}
