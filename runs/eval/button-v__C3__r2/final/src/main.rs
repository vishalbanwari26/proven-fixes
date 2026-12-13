//! Button B1 (PA0) toggles the blue LED LD6 (PD15) on the STM32F4 Discovery.
//! Every press (rising edge on PA0) toggles the LED once and prints
//! `BLUE on` or `BLUE off` over USART2 (PA2/PA3, 115200 baud).
//!
//! - PA0 is interrupt-driven (EXTI0), so short presses are not missed.
//! - SysTick provides a 1 ms millisecond counter used to ignore contact
//!   bounce: a rising edge within `DEBOUNCE_MS` of the last accepted click
//!   is discarded.
//! - The interrupt handlers only touch atomics; the main loop owns the LED
//!   and the serial port.

#![no_main]
#![no_std]

use core::sync::atomic::{AtomicU32, Ordering};

use cortex_m::peripheral::{syst::SystClkSource, NVIC};
use cortex_m_rt::{entry, exception};
use panic_halt as _;
use stm32f4xx_hal::{
    gpio::{Edge, ExtiPin},
    interrupt, pac,
    prelude::*,
    rcc::Config,
    serial::Serial,
    syscfg::SysCfgExt,
};

/// Rising edges within this many ms of the last accepted click are treated as bounce.
const DEBOUNCE_MS: u32 = 30;

/// Milliseconds since boot, incremented by SysTick every 1 ms.
static MS: AtomicU32 = AtomicU32::new(0);
/// Time of the last accepted click. Starts far enough in the past that the first press counts.
static LAST_CLICK_MS: AtomicU32 = AtomicU32::new(0u32.wrapping_sub(DEBOUNCE_MS));
/// Number of accepted clicks not yet handled by the main loop.
static PENDING: AtomicU32 = AtomicU32::new(0);

#[exception]
fn SysTick() {
    MS.fetch_add(1, Ordering::Relaxed);
}

#[interrupt]
fn EXTI0() {
    // Clear the EXTI line 0 pending flag (PA0) so this edge is not re-entered.
    unsafe { (*pac::EXTI::ptr()).pr().write(|w| w.bits(1)) };

    let now = MS.load(Ordering::Relaxed);
    let last = LAST_CLICK_MS.load(Ordering::Relaxed);
    if now.wrapping_sub(last) >= DEBOUNCE_MS {
        LAST_CLICK_MS.store(now, Ordering::Relaxed);
        PENDING.fetch_add(1, Ordering::Relaxed);
    }
}

#[entry]
fn main() -> ! {
    let mut cp = cortex_m::Peripherals::take().unwrap();
    let dp = pac::Peripherals::take().unwrap();

    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));

    // USART2 on PA2 (TX) / PA3 (RX) at 115200 baud.
    let gpioa = dp.GPIOA.split(&mut rcc);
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

    // Blue LED LD6 on PD15, starts off.
    let gpiod = dp.GPIOD.split(&mut rcc);
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();
    let mut on = false;

    // User button B1 on PA0 (active high, external pull-down), rising-edge EXTI0.
    let mut button = gpioa.pa0.into_pull_down_input();
    let mut syscfg = dp.SYSCFG.constrain(&mut rcc);
    let mut exti = dp.EXTI;
    button.make_interrupt_source(&mut syscfg);
    button.trigger_on_edge(&mut exti, Edge::Rising);
    button.enable_interrupt(&mut exti);
    button.clear_interrupt_pending_bit();

    // SysTick: 1 ms tick from the 16 MHz core clock.
    cp.SYST.set_clock_source(SystClkSource::Core);
    cp.SYST.set_reload(16_000 - 1);
    cp.SYST.clear_current();
    cp.SYST.enable_counter();
    cp.SYST.enable_interrupt();

    // Setup done.
    for &b in b"ready\r\n" {
        let _ = nb::block!(tx.write(b));
    }

    // Enable the EXTI0 interrupt and global interrupts.
    unsafe {
        NVIC::unmask(interrupt::EXTI0);
        cortex_m::interrupt::enable();
    }

    loop {
        if PENDING.load(Ordering::Relaxed) > 0 {
            PENDING.fetch_sub(1, Ordering::Relaxed);

            on = !on;
            if on {
                led.set_high();
            } else {
                led.set_low();
            }

            let msg: &[u8] = if on { b"BLUE on\r\n" } else { b"BLUE off\r\n" };
            for &b in msg {
                let _ = nb::block!(tx.write(b));
            }
        }
    }
}
