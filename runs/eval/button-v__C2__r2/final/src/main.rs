//! Button B1 (PA0) toggles the blue LED LD6 (PD15).
//! Status and events are printed over USART2 (PA2/PA3) at 115200 baud.

#![no_main]
#![no_std]

use core::sync::atomic::{AtomicU32, Ordering};

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    gpio::Edge,
    pac::{self, interrupt},
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
};
use stm32f4xx_hal::gpio::ExtiPin;
use stm32f4xx_hal::syscfg::SysCfgExt;

/// Number of button clicks seen by the EXTI0 interrupt and not yet handled by main.
static CLICKS: AtomicU32 = AtomicU32::new(0);

fn write_bytes(tx: &mut Tx<pac::USART2>, msg: &[u8]) {
    for &byte in msg {
        let _ = nb::block!(tx.write(byte));
    }
}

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

    // LD6 (blue) on PD15, starts off.
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();
    let mut led_on = false;

    // B1 user button on PA0, active high on the Discovery board.
    // Rising-edge EXTI interrupt so every press counts once.
    let mut button = gpioa.pa0.into_pull_down_input();
    let mut syscfg = dp.SYSCFG.constrain(&mut rcc);
    button.make_interrupt_source(&mut syscfg);
    button.trigger_on_edge(&mut dp.EXTI, Edge::Rising);
    button.enable_interrupt(&mut dp.EXTI);

    unsafe { pac::NVIC::unmask(pac::Interrupt::EXTI0) };

    write_bytes(&mut tx, b"ready\r\n");

    loop {
        // Take all clicks recorded so far; each one toggles the LED once.
        let pending = CLICKS.swap(0, Ordering::AcqRel);
        for _ in 0..pending {
            led_on = !led_on;
            if led_on {
                led.set_high();
                write_bytes(&mut tx, b"BLUE on\r\n");
            } else {
                led.set_low();
                write_bytes(&mut tx, b"BLUE off\r\n");
            }
        }
    }
}

#[interrupt]
fn EXTI0() {
    // Clear the pending bit for line 0 (write 1 to clear), then record the click.
    unsafe { (*pac::EXTI::ptr()).pr().write(|w| w.bits(1 << 0)) };
    CLICKS.fetch_add(1, Ordering::AcqRel);
}
