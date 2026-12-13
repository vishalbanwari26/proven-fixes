//! Small command shell over USART2 (PA2/PA3, 115200 8N1) on the STM32F4 Discovery.
//!
//! Commands (each one line ending in `\r\n`, one reply line each):
//!   PING             -> PONG
//!   ADD a b          -> a + b (decimal, a and b in 0..=1000000)
//!   CRC h1 h2 ...    -> CRC-16/MODBUS of the bytes (1..=32 two-digit hex bytes), 4 uppercase hex digits
//!   anything else    -> ERR
//!
//! Reception is interrupt driven and buffered in a ring, so back-to-back commands
//! that arrive while a reply is being transmitted are not lost to overrun.

#![no_main]
#![no_std]

use core::cell::RefCell;

use cortex_m::interrupt::{self as ci, Mutex};
use cortex_m::peripheral::NVIC;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac::{self, interrupt},
    prelude::*,
    rcc::Config,
    serial::{Config as SerialConfig, Serial, Tx},
};

const RX_CAP: usize = 256;
const LINE_CAP: usize = 128;
const MAX_TOKENS: usize = 34; // command word + up to 32 CRC bytes (+ slack)
const MAX_CRC_BYTES: usize = 32;
const ADD_LIMIT: u32 = 1_000_000;
const HEX: &[u8; 16] = b"0123456789ABCDEF";

/// Ring buffer of received bytes, filled by the USART2 interrupt.
struct Ring {
    buf: [u8; RX_CAP],
    head: usize,
    tail: usize,
}

impl Ring {
    const fn new() -> Self {
        Ring {
            buf: [0; RX_CAP],
            head: 0,
            tail: 0,
        }
    }
}

static RX: Mutex<RefCell<Ring>> = Mutex::new(RefCell::new(Ring::new()));

/// USART2 RX interrupt: move every received byte into the ring.
#[interrupt]
fn USART2() {
    // SAFETY: only reads/clears status and data registers of USART2, which the
    // main context never touches directly (it only uses the HAL Tx half).
    let usart = unsafe { &*pac::USART2::ptr() };
    let sr = usart.sr().read();
    // Reading DR after SR clears RXNE and any overrun flag.
    let byte = usart.dr().read().dr().bits() as u8;
    if sr.rxne().bit_is_set() {
        ci::free(|cs| {
            let mut ring = RX.borrow(cs).borrow_mut();
            let next = (ring.head + 1) % RX_CAP;
            if next != ring.tail {
                let head = ring.head;
                ring.buf[head] = byte;
                ring.head = next;
            }
        });
    }
}

/// Take the next received byte, if any.
fn pop() -> Option<u8> {
    ci::free(|cs| {
        let mut ring = RX.borrow(cs).borrow_mut();
        if ring.tail == ring.head {
            None
        } else {
            let byte = ring.buf[ring.tail];
            ring.tail = (ring.tail + 1) % RX_CAP;
            Some(byte)
        }
    })
}

fn put(tx: &mut Tx<pac::USART2>, byte: u8) {
    let _ = nb::block!(tx.write(byte));
}

fn put_all(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    for &b in bytes {
        put(tx, b);
    }
}

/// Split a line on single spaces. Empty tokens (leading, trailing or doubled
/// spaces, or an empty line) and too many tokens yield `None`.
fn tokenize<'a>(line: &'a [u8], out: &mut [&'a [u8]; MAX_TOKENS]) -> Option<usize> {
    let mut n = 0;
    for tok in line.split(|&b| b == b' ') {
        if tok.is_empty() || n == MAX_TOKENS {
            return None;
        }
        out[n] = tok;
        n += 1;
    }
    Some(n)
}

/// Parse a decimal number in 0..=ADD_LIMIT. Only ASCII digits are accepted.
fn parse_dec(tok: &[u8]) -> Option<u32> {
    if tok.is_empty() {
        return None;
    }
    let mut v: u32 = 0;
    for &c in tok {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + u32::from(c - b'0');
        if v > ADD_LIMIT {
            return None;
        }
    }
    Some(v)
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Parse a two-digit hex byte.
fn parse_hex_byte(tok: &[u8]) -> Option<u8> {
    if tok.len() != 2 {
        return None;
    }
    Some((hex_val(tok[0])? << 4) | hex_val(tok[1])?)
}

/// CRC-16/MODBUS: poly 0x8005 (reflected 0xA001), init 0xFFFF, no final xor.
fn crc16_modbus(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= u16::from(b);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xA001;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

/// Handle one complete command line (without its line terminator) and write the reply line.
fn handle_line(tx: &mut Tx<pac::USART2>, line: &[u8]) {
    let mut toks: [&[u8]; MAX_TOKENS] = [&[]; MAX_TOKENS];
    let n = match tokenize(line, &mut toks) {
        Some(n) => n,
        None => return reply_err(tx),
    };

    match toks[0] {
        b"PING" if n == 1 => put_all(tx, b"PONG\r\n"),

        b"ADD" if n == 3 => {
            match (parse_dec(toks[1]), parse_dec(toks[2])) {
                (Some(a), Some(b)) => {
                    // Both operands are <= 1000000, so the sum fits in u32.
                    let mut digits = [0u8; 10];
                    let mut i = digits.len();
                    let mut sum = a + b;
                    loop {
                        i -= 1;
                        digits[i] = b'0' + (sum % 10) as u8;
                        sum /= 10;
                        if sum == 0 {
                            break;
                        }
                    }
                    put_all(tx, &digits[i..]);
                    put_all(tx, b"\r\n");
                }
                _ => reply_err(tx),
            }
        }

        b"CRC" if (2..=MAX_CRC_BYTES + 1).contains(&n) => {
            let mut data = [0u8; MAX_CRC_BYTES];
            let count = n - 1;
            for (i, tok) in toks[1..n].iter().enumerate() {
                match parse_hex_byte(tok) {
                    Some(v) => data[i] = v,
                    None => return reply_err(tx),
                }
            }
            let crc = crc16_modbus(&data[..count]);
            let mut out = [0u8; 6];
            for i in 0..4 {
                out[i] = HEX[((crc >> (12 - 4 * i)) & 0xF) as usize];
            }
            out[4] = b'\r';
            out[5] = b'\n';
            put_all(tx, &out);
        }

        _ => reply_err(tx),
    }
}

fn reply_err(tx: &mut Tx<pac::USART2>) {
    put_all(tx, b"ERR\r\n");
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);

    let tx_pin = gpioa.pa2;
    let rx_pin = gpioa.pa3;

    let serial = Serial::new(
        dp.USART2,
        (tx_pin, rx_pin),
        SerialConfig::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();

    let (mut tx, mut rx) = serial.split();

    // Start receiving into the ring before announcing readiness.
    rx.listen();
    // SAFETY: the handler is installed above and only touches the shared ring
    // through a critical section.
    unsafe { NVIC::unmask(pac::Interrupt::USART2) };

    put_all(&mut tx, b"ready\r\n");

    let mut line = [0u8; LINE_CAP];
    let mut len = 0usize;
    let mut overflow = false;

    loop {
        let byte = match pop() {
            Some(b) => b,
            None => continue,
        };
        match byte {
            b'\n' => {
                if overflow {
                    reply_err(&mut tx);
                } else {
                    handle_line(&mut tx, &line[..len]);
                }
                len = 0;
                overflow = false;
            }
            b'\r' => {}
            _ => {
                if len < LINE_CAP {
                    line[len] = byte;
                    len += 1;
                } else {
                    overflow = true;
                }
            }
        }
    }
}
