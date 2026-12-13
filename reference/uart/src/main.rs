//! Reference: a line-based command shell on USART2 (PING, ADD, CRC), interrupt-driven receive.
#![no_main]
#![no_std]

use core::cell::RefCell;
use cortex_m::interrupt::Mutex;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac::{self, interrupt, Interrupt},
    prelude::*,
    rcc::Config,
    serial::{Event, Rx, Serial, Tx},
};

/// Bytes received by the USART2 interrupt, waiting for the main loop.
struct Ring {
    data: [u8; 256],
    head: usize,
    tail: usize,
}

static RX: Mutex<RefCell<Option<Rx<pac::USART2>>>> = Mutex::new(RefCell::new(None));
static RING: Mutex<RefCell<Ring>> = Mutex::new(RefCell::new(Ring { data: [0; 256], head: 0, tail: 0 }));

#[interrupt]
fn USART2() {
    cortex_m::interrupt::free(|cs| {
        if let Some(rx) = RX.borrow(cs).borrow_mut().as_mut() {
            while let Ok(byte) = rx.read() {
                let mut ring = RING.borrow(cs).borrow_mut();
                let next = (ring.head + 1) % 256;
                if next != ring.tail {
                    let head = ring.head;
                    ring.data[head] = byte;
                    ring.head = next;
                }
            }
        }
    });
}

fn pop() -> Option<u8> {
    cortex_m::interrupt::free(|cs| {
        let mut ring = RING.borrow(cs).borrow_mut();
        if ring.head == ring.tail {
            None
        } else {
            let byte = ring.data[ring.tail];
            ring.tail = (ring.tail + 1) % 256;
            Some(byte)
        }
    })
}

fn send(tx: &mut Tx<pac::USART2>, text: &[u8]) {
    for &byte in text {
        let _ = nb::block!(tx.write(byte));
    }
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

fn parse_decimal(word: &[u8]) -> Option<u32> {
    if word.is_empty() {
        return None;
    }
    let mut value: u32 = 0;
    for &c in word {
        if !c.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add((c - b'0') as u32)?;
    }
    Some(value)
}

fn hex_value(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'A'..=b'F' => Some(c - b'A' + 10),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    }
}

fn crc16_modbus(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in bytes {
        crc ^= b as u16;
        for _ in 0..8 {
            crc = if crc & 1 != 0 { (crc >> 1) ^ 0xA001 } else { crc >> 1 };
        }
    }
    crc
}

fn handle(tx: &mut Tx<pac::USART2>, line: &[u8]) {
    let mut words = line.split(|&c| c == b' ').filter(|w| !w.is_empty());
    match words.next() {
        Some(b"PING") if words.next().is_none() => send(tx, b"PONG\r\n"),
        Some(b"ADD") => {
            let a = words.next().and_then(parse_decimal);
            let b = words.next().and_then(parse_decimal);
            match (a, b, words.next()) {
                (Some(a), Some(b), None) => {
                    send_number(tx, a + b);
                    send(tx, b"\r\n");
                }
                _ => send(tx, b"ERR\r\n"),
            }
        }
        Some(b"CRC") => {
            let mut data = [0u8; 32];
            let mut count = 0;
            let mut ok = true;
            for word in words {
                if word.len() != 2 || count == 32 {
                    ok = false;
                    break;
                }
                match (hex_value(word[0]), hex_value(word[1])) {
                    (Some(h), Some(l)) => {
                        data[count] = h << 4 | l;
                        count += 1;
                    }
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && count > 0 {
                let crc = crc16_modbus(&data[..count]);
                let hex = b"0123456789ABCDEF";
                let out = [
                    hex[(crc >> 12) as usize & 15],
                    hex[(crc >> 8) as usize & 15],
                    hex[(crc >> 4) as usize & 15],
                    hex[crc as usize & 15],
                    b'\r',
                    b'\n',
                ];
                send(tx, &out);
            } else {
                send(tx, b"ERR\r\n");
            }
        }
        _ => send(tx, b"ERR\r\n"),
    }
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let mut serial = serial;
    serial.listen(Event::RxNotEmpty);
    let (mut tx, rx) = serial.split();
    cortex_m::interrupt::free(|cs| RX.borrow(cs).replace(Some(rx)));
    unsafe { cortex_m::peripheral::NVIC::unmask(Interrupt::USART2) };
    send(&mut tx, b"ready\r\n");

    let mut line = [0u8; 128];
    let mut len = 0;
    loop {
        match pop() {
            Some(b'\n') => {
                let mut end = len;
                if end > 0 && line[end - 1] == b'\r' {
                    end -= 1;
                }
                handle(&mut tx, &line[..end]);
                len = 0;
            }
            Some(byte) => {
                if len < line.len() {
                    line[len] = byte;
                    len += 1;
                }
            }
            None => {}
        }
    }
}
