//! Reference: B1 click toggles LD6 (blue, PD15) and reports it on USART2.
#![no_main]
#![no_std]

use core::cell::RefCell;
use core::sync::atomic::{AtomicU32, Ordering};
use cortex_m::interrupt::Mutex;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    gpio::{Edge, Input, PA0},
    pac::{self, interrupt, Interrupt},
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
};

static BUTTON: Mutex<RefCell<Option<PA0<Input>>>> = Mutex::new(RefCell::new(None));
static CLICKS: AtomicU32 = AtomicU32::new(0);

#[interrupt]
fn EXTI0() {
    cortex_m::interrupt::free(|cs| {
        if let Some(button) = BUTTON.borrow(cs).borrow_mut().as_mut() {
            button.clear_interrupt_pending_bit();
        }
    });
    CLICKS.fetch_add(1, Ordering::Relaxed);
}

fn send(tx: &mut Tx<pac::USART2>, text: &[u8]) {
    for &byte in text {
        let _ = nb::block!(tx.write(byte));
    }
}

#[entry]
fn main() -> ! {
    let mut dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);
    let mut syscfg = dp.SYSCFG.constrain(&mut rcc);

    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();

    let mut button = gpioa.pa0.into_pull_down_input();
    button.make_interrupt_source(&mut syscfg);
    button.trigger_on_edge(&mut dp.EXTI, Edge::Rising);
    button.enable_interrupt(&mut dp.EXTI);
    cortex_m::interrupt::free(|cs| BUTTON.borrow(cs).replace(Some(button)));
    unsafe { cortex_m::peripheral::NVIC::unmask(Interrupt::EXTI0) };

    send(&mut tx, b"ready\r\n");
    let mut seen = 0u32;
    let mut on = false;
    loop {
        let clicks = CLICKS.load(Ordering::Relaxed);
        while seen != clicks {
            seen = seen.wrapping_add(1);
            on = !on;
            if on {
                led.set_high();
                send(&mut tx, b"BLUE on\r\n");
            } else {
                led.set_low();
                send(&mut tx, b"BLUE off\r\n");
            }
        }
    }
}
