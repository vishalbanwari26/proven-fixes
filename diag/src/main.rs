//! Diagnostic: TIM2 tick every 200 ms, and every received UART line echoed as hex.
#![no_main]
#![no_std]

use core::cell::RefCell;
use core::sync::atomic::{AtomicU32, Ordering};
use cortex_m::interrupt::Mutex;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac::{self, interrupt, Interrupt, TIM2},
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
    timer::{CounterUs, Event},
};

static TIMER: Mutex<RefCell<Option<CounterUs<TIM2>>>> = Mutex::new(RefCell::new(None));
static TICKS: AtomicU32 = AtomicU32::new(0);

#[interrupt]
fn TIM2() {
    cortex_m::interrupt::free(|cs| {
        if let Some(timer) = TIMER.borrow(cs).borrow_mut().as_mut() {
            let _ = timer.wait();
        }
    });
    TICKS.fetch_add(1, Ordering::Relaxed);
}

fn send(tx: &mut Tx<pac::USART2>, text: &[u8]) {
    for &byte in text {
        let _ = nb::block!(tx.write(byte));
    }
}

fn send_hex(tx: &mut Tx<pac::USART2>, byte: u8) {
    let hex = b"0123456789ABCDEF";
    send(tx, &[hex[(byte >> 4) as usize], hex[(byte & 15) as usize], b' ']);
}

fn send_number(tx: &mut Tx<pac::USART2>, mut value: u32) {
    let mut digits = [0u8; 10];
    let mut count = 0;
    loop {
        digits[count] = b'0' + (value % 10) as u8;
        count += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    while count > 0 {
        count -= 1;
        let _ = nb::block!(tx.write(digits[count]));
    }
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    #[cfg(feature = "pll")]
    let mut rcc = dp.RCC.freeze(Config::hse(8.MHz()).sysclk(168.MHz()));
    #[cfg(not(feature = "pll"))]
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, mut rx) = serial.split();

    let mut timer = dp.TIM2.counter_us(&mut rcc);
    timer.start(200.millis()).unwrap();
    timer.listen(Event::Update);
    cortex_m::interrupt::free(|cs| TIMER.borrow(cs).replace(Some(timer)));
    unsafe { cortex_m::peripheral::NVIC::unmask(Interrupt::TIM2) };

    send(&mut tx, b"ready\r\n");
    let mut printed = 0u32;
    let mut line = [0u8; 64];
    let mut len = 0usize;
    let mut errors = 0u32;
    loop {
        match rx.read() {
            Ok(byte) => {
                if len < line.len() {
                    line[len] = byte;
                    len += 1;
                }
                if byte == b'\n' {
                    send(&mut tx, b"rx ");
                    for &b in &line[..len] {
                        send_hex(&mut tx, b);
                    }
                    send(&mut tx, b"err ");
                    send_number(&mut tx, errors);
                    send(&mut tx, b"\r\n");
                    len = 0;
                }
            }
            Err(nb::Error::Other(_)) => errors += 1,
            Err(nb::Error::WouldBlock) => {}
        }
        let ticks = TICKS.load(Ordering::Relaxed);
        if printed != ticks {
            printed = ticks;
            send(&mut tx, b"t ");
            send_number(&mut tx, printed);
            send(&mut tx, b"\r\n");
        }
    }
}
