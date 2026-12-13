//! Button B1 (PA0) toggles the blue LED LD6 (PD15) on the STM32F4 Discovery.
//! Status is printed over USART2 (PA2/PA3) at 115200 baud.

#![no_main]
#![no_std]

use core::sync::atomic::{AtomicBool, Ordering};

use cortex_m::asm;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    gpio::{Edge, ExtiPin},
    interrupt,
    pac,
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
    syscfg::SysCfgExt,
};

/// Set by the EXTI0 interrupt on each rising edge of B1.
static PRESSED: AtomicBool = AtomicBool::new(false);

/// Debounce window: 20 ms at the 16 MHz HSI sysclk.
const DEBOUNCE_CYCLES: u32 = 16_000_000 / 1000 * 20;

fn send(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    for &b in bytes {
        let _ = nb::block!(tx.write(b));
    }
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);
    let mut syscfg = dp.SYSCFG.constrain(&mut rcc);
    let mut exti = dp.EXTI;

    // USART2 on PA2 (TX) / PA3 (RX), 115200 baud.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    // Blue LED LD6 on PD15, starts off.
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();
    let mut on = false;

    // User button B1 on PA0 (active high, external pull-down), rising-edge EXTI.
    let mut button = gpioa.pa0.into_pull_down_input();
    button.make_interrupt_source(&mut syscfg);
    button.trigger_on_edge(&mut exti, Edge::Rising);
    button.enable_interrupt(&mut exti);

    send(&mut tx, b"ready\r\n");

    unsafe { cortex_m::peripheral::NVIC::unmask(pac::Interrupt::EXTI0) };

    loop {
        if PRESSED.swap(false, Ordering::AcqRel) {
            led.toggle();
            on = !on;
            if on {
                send(&mut tx, b"BLUE on\r\n");
            } else {
                send(&mut tx, b"BLUE off\r\n");
            }
            // Ignore contact bounce: any edges during this window are dropped.
            asm::delay(DEBOUNCE_CYCLES);
            PRESSED.store(false, Ordering::Release);
        }
    }
}

#[interrupt]
fn EXTI0() {
    // Clear the pending flag for line 0 so the interrupt does not re-fire.
    unsafe {
        (*pac::EXTI::ptr()).pr().write(|w| w.pr0().clear_bit_by_one());
    }
    PRESSED.store(true, Ordering::Release);
}
