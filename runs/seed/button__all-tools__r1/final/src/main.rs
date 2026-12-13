//! Button B1 (PA0) toggles LD4 (PD12) on the STM32F4 Discovery.
//! Status messages go out over USART2 (PA2 TX / PA3 RX) at 115200 baud.
//!
//! Click detection is interrupt driven: a rising edge on PA0 raises EXTI0,
//! whose handler sets a flag. The main loop consumes the flag, toggles the
//! LED and prints the new state. After each counted click the main loop
//! ignores further edges for a short lockout window so contact bounce
//! cannot count one click twice.

#![no_main]
#![no_std]

use core::sync::atomic::{AtomicBool, Ordering};

use cortex_m::asm;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    gpio::{Edge, ExtiPin},
    pac::{self, interrupt, Interrupt, NVIC},
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
    syscfg::SysCfgExt,
};

/// Set by the EXTI0 handler when a rising edge on PA0 is seen.
static CLICK: AtomicBool = AtomicBool::new(false);

/// Lockout after a counted click: 20 ms at the 16 MHz HSI system clock.
const LOCKOUT_CYCLES: u32 = 16_000_000 / 1000 * 20;

fn put(tx: &mut Tx<pac::USART2>, s: &[u8]) {
    for &b in s {
        let _ = nb::block!(tx.write(b));
    }
}

#[interrupt]
fn EXTI0() {
    // Clear the pending bit for line 0 so the interrupt does not re-fire.
    unsafe { (*pac::EXTI::ptr()).pr().write(|w| w.bits(1 << 0)) };
    CLICK.store(true, Ordering::Release);
}

#[entry]
fn main() -> ! {
    let mut dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let mut syscfg = dp.SYSCFG.constrain(&mut rcc);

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
    let (mut tx, _) = serial.split();

    // LD4 (PD12) green LED, starts off.
    let mut led = gpiod.pd12.into_push_pull_output();
    let _ = led.set_low();
    let mut led_on = false;

    // B1 (PA0) user button, active high on the Discovery board.
    let mut button = gpioa.pa0.into_pull_down_input();
    button.make_interrupt_source(&mut syscfg);
    button.trigger_on_edge(&mut dp.EXTI, Edge::Rising);
    button.enable_interrupt(&mut dp.EXTI);

    put(&mut tx, b"ready\r\n");

    unsafe { NVIC::unmask(Interrupt::EXTI0) };

    loop {
        if CLICK.swap(false, Ordering::AcqRel) {
            led_on = !led_on;
            if led_on {
                let _ = led.set_high();
                put(&mut tx, b"LED on\r\n");
            } else {
                let _ = led.set_low();
                put(&mut tx, b"LED off\r\n");
            }

            // Ignore contact bounce, then discard any edges seen meanwhile.
            asm::delay(LOCKOUT_CYCLES);
            CLICK.store(false, Ordering::Release);
            button.clear_interrupt_pending_bit();
        }
    }
}
