//! USART2 (PA2/PA3, 115200 baud) prints `ready`, then every click of the
//! user button B1 (PA0) toggles the blue LED LD6 (PD15) and prints
//! `BLUE on` / `BLUE off` to match the new state.

#![no_main]
#![no_std]

use core::cell::RefCell;
use core::sync::atomic::{AtomicU32, Ordering};

use cortex_m::interrupt::Mutex;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    gpio::{Edge, ExtiPin, Input, Pin},
    interrupt, pac,
    prelude::*,
    rcc::Config,
    serial::{self, Serial},
    syscfg::SysCfgExt,
};

/// The button pin (PA0), shared with the EXTI0 handler so it can clear the
/// pending bit.
static BUTTON: Mutex<RefCell<Option<Pin<'A', 0, Input>>>> = Mutex::new(RefCell::new(None));

/// Number of rising edges seen by the EXTI0 handler that the main loop has
/// not yet handled. Each click increments it exactly once.
static PENDING_CLICKS: AtomicU32 = AtomicU32::new(0);

#[entry]
fn main() -> ! {
    let mut dp = pac::Peripherals::take().unwrap();

    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 on PA2 (TX) / PA3 (RX), 115200 8N1.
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

    // Blue LED LD6 on PD15, starts off.
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();

    // User button B1 on PA0, external pull-down, EXTI0 on rising edge.
    let mut syscfg = dp.SYSCFG.constrain(&mut rcc);
    let mut button = gpioa.pa0.into_pull_down_input();
    button.make_interrupt_source(&mut syscfg);
    button.trigger_on_edge(&mut dp.EXTI, Edge::Rising);
    button.enable_interrupt(&mut dp.EXTI);

    cortex_m::interrupt::free(|cs| {
        BUTTON.borrow(cs).replace(Some(button));
    });

    // Unmask EXTI0 in the NVIC only after everything is configured.
    unsafe {
        cortex_m::peripheral::NVIC::unmask(interrupt::EXTI0);
    }

    // Setup complete.
    for &byte in b"ready\r\n" {
        nb::block!(tx.write(byte)).ok();
    }

    let mut on = false;
    loop {
        // Take every click the ISR has recorded so far, one toggle per click.
        // Clicks that arrive during this loop are picked up on the next pass.
        let clicks = PENDING_CLICKS.swap(0, Ordering::AcqRel);
        for _ in 0..clicks {
            on = !on;
            if on {
                led.set_high();
            } else {
                led.set_low();
            }
            let msg: &[u8] = if on { b"BLUE on\r\n" } else { b"BLUE off\r\n" };
            for &byte in msg {
                nb::block!(tx.write(byte)).ok();
            }
        }
    }
}

#[interrupt]
fn EXTI0() {
    cortex_m::interrupt::free(|cs| {
        if let Some(button) = BUTTON.borrow(cs).borrow_mut().as_mut() {
            button.clear_interrupt_pending_bit();
        }
    });
    PENDING_CLICKS.fetch_add(1, Ordering::AcqRel);
}
