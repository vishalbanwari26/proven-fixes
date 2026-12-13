//! Button B1 (PA0) toggles the blue LED LD6 (PD15) on the STM32F4 Discovery.
//! Status lines are sent over USART2 (PA2 TX / PA3 RX) at 115200 baud.
//!
//! Each button press is a rising edge on EXTI line 0. The interrupt handler
//! only counts the press and clears the EXTI flag; the main loop handles each
//! counted press by toggling LD6 and printing the new state.

#![no_main]
#![no_std]

use core::fmt::Write;
use core::sync::atomic::{AtomicU32, Ordering};

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    gpio::{Edge, ExtiPin},
    pac::{self, interrupt, Interrupt},
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
    syscfg::SysCfgExt,
};

/// Button presses seen by the EXTI0 handler that main has not handled yet.
static PENDING_PRESSES: AtomicU32 = AtomicU32::new(0);

#[interrupt]
fn EXTI0() {
    // Clear the EXTI line 0 pending flag (write 1 to clear) so the line does
    // not fire again for the same edge.
    unsafe { (*pac::EXTI::ptr()).pr().write(|w| w.bits(1 << 0)) };
    PENDING_PRESSES.fetch_add(1, Ordering::SeqCst);
}

#[entry]
fn main() -> ! {
    let mut dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);
    let mut syscfg = dp.SYSCFG.constrain(&mut rcc);

    // USART2 on PA2 (TX) / PA3 (RX), 115200 baud.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx): (Tx<pac::USART2>, _) = serial.split();

    // LD6 (blue) on PD15, starts off.
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();
    let mut led_on = false;

    // B1 on PA0: EXTI line 0, rising edge (button press).
    let mut button = gpioa.pa0.into_pull_down_input();
    button.make_interrupt_source(&mut syscfg);
    button.trigger_on_edge(&mut dp.EXTI, Edge::Rising);
    button.enable_interrupt(&mut dp.EXTI);
    button.clear_interrupt_pending_bit();

    unsafe {
        cortex_m::peripheral::NVIC::unmask(Interrupt::EXTI0);
    }

    let _ = tx.write_str("ready\r\n");

    loop {
        // Only main decrements, so a non-zero count is safe to consume.
        if PENDING_PRESSES.load(Ordering::SeqCst) > 0 {
            PENDING_PRESSES.fetch_sub(1, Ordering::SeqCst);

            led_on = !led_on;
            if led_on {
                led.set_high();
                let _ = tx.write_str("BLUE on\r\n");
            } else {
                led.set_low();
                let _ = tx.write_str("BLUE off\r\n");
            }
        }
    }
}
