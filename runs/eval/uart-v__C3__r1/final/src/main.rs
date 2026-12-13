//! Small command shell over USART2 (PA2/PA3, 115200 baud) on the STM32F4 Discovery.
//!
//! Bytes are received in the USART2 RXNE interrupt into a ring buffer, so bursts of
//! back-to-back commands are never lost while a response is being written.
//! The main loop assembles lines (terminated by `\n`, with an optional preceding `\r`)
//! and answers each one:
//!   HELLO            -> HI
//!   MUL a b          -> a*b in decimal (a, b in 0..=1000)
//!   SUM h1 .. hN     -> 8-bit sum of N (1..=32) two-digit hex bytes, as 2 uppercase hex digits
//!   anything else    -> ERR

#![no_main]
#![no_std]

use core::cell::RefCell;

use cortex_m::interrupt::Mutex;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    interrupt,
    pac,
    prelude::*,
    rcc::Config,
    serial::{Rx, RxListen, Serial, Tx},
};

/// Size of the interrupt-fed receive ring buffer.
const RING: usize = 256;
/// Longest line accepted; longer lines are answered with ERR.
const LINE_MAX: usize = 128;
/// Maximum number of space-separated tokens in a valid command ("SUM" + 32 bytes).
const MAX_TOK: usize = 33;

struct Ring {
    buf: [u8; RING],
    head: usize,
    tail: usize,
}

static RX_BUF: Mutex<RefCell<Ring>> = Mutex::new(RefCell::new(Ring {
    buf: [0; RING],
    head: 0,
    tail: 0,
}));

/// USART2 receive interrupt: drain the data register into the ring buffer.
#[interrupt]
fn USART2() {
    // SAFETY: we only touch USART2's status and data registers, and the main
    // thread never holds a reference to them, only to the owned `Rx`/`Tx` halves.
    let usart = unsafe { &*pac::USART2::ptr() };
    // Read SR before DR so that overrun/framing flags are cleared by the DR read.
    let sr = usart.sr().read();
    let byte = usart.dr().read().dr().bits() as u8;
    if sr.rxne().bit_is_set() {
        cortex_m::interrupt::free(|cs| {
            let mut r = RX_BUF.borrow(cs).borrow_mut();
            let next = (r.head + 1) % RING;
            if next != r.tail {
                let h = r.head;
                r.buf[h] = byte;
                r.head = next;
            }
            // If the buffer is full the byte is dropped; that cannot happen in
            // practice because the main loop drains far faster than input arrives.
        });
    }
}

/// Pop the oldest received byte, if any.
fn pop_byte() -> Option<u8> {
    cortex_m::interrupt::free(|cs| {
        let mut r = RX_BUF.borrow(cs).borrow_mut();
        if r.tail == r.head {
            None
        } else {
            let b = r.buf[r.tail];
            r.tail = (r.tail + 1) % RING;
            Some(b)
        }
    })
}

fn put(tx: &mut Tx<pac::USART2>, s: &[u8]) {
    for &b in s {
        let _ = nb::block!(tx.write(b));
    }
}

fn put_dec(tx: &mut Tx<pac::USART2>, mut v: u32) {
    let mut buf = [0u8; 10];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    put(tx, &buf[i..]);
}

/// Split on single spaces. Empty tokens (leading, trailing or doubled spaces, or an
/// empty line) make the line invalid. Returns the token count, or None.
fn split_tokens<'a>(line: &'a [u8], out: &mut [&'a [u8]]) -> Option<usize> {
    let mut n = 0;
    for part in line.split(|&c| c == b' ') {
        if part.is_empty() || n == out.len() {
            return None;
        }
        out[n] = part;
        n += 1;
    }
    Some(n)
}

/// Parse a decimal number in 0..=1000. Any other text yields None.
fn parse_dec_le_1000(tok: &[u8]) -> Option<u32> {
    if tok.is_empty() {
        return None;
    }
    let mut v: u32 = 0;
    for &c in tok {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + (c - b'0') as u32;
        if v > 1000 {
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
    Some(hex_val(tok[0])? << 4 | hex_val(tok[1])?)
}

/// Handle one complete command line (without its line terminator).
fn handle(tx: &mut Tx<pac::USART2>, line: &[u8]) {
    let mut toks: [&[u8]; MAX_TOK] = [&[]; MAX_TOK];
    let n = match split_tokens(line, &mut toks) {
        Some(n) => n,
        None => {
            put(tx, b"ERR\r\n");
            return;
        }
    };

    match toks[0] {
        b"HELLO" if n == 1 => put(tx, b"HI\r\n"),

        b"MUL" if n == 3 => {
            match (parse_dec_le_1000(toks[1]), parse_dec_le_1000(toks[2])) {
                (Some(a), Some(b)) => {
                    put_dec(tx, a * b);
                    put(tx, b"\r\n");
                }
                _ => put(tx, b"ERR\r\n"),
            }
        }

        b"SUM" if n >= 2 => {
            let mut sum: u8 = 0;
            let mut ok = true;
            for tok in &toks[1..n] {
                match parse_hex_byte(tok) {
                    Some(v) => sum = sum.wrapping_add(v),
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                put(
                    tx,
                    &[HEX[(sum >> 4) as usize], HEX[(sum & 0x0F) as usize], b'\r', b'\n'],
                );
            } else {
                put(tx, b"ERR\r\n");
            }
        }

        _ => put(tx, b"ERR\r\n"),
    }
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));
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

    let (mut tx, mut rx): (Tx<pac::USART2>, Rx<pac::USART2>) = serial.split();

    // Enable the RXNE interrupt and unmask USART2 in the NVIC.
    rx.listen();
    unsafe { cortex_m::peripheral::NVIC::unmask(pac::Interrupt::USART2) };

    put(&mut tx, b"ready\r\n");

    let mut line = [0u8; LINE_MAX];
    let mut len = 0usize;
    let mut overflow = false;

    loop {
        let b = match pop_byte() {
            Some(b) => b,
            None => continue,
        };

        if b == b'\n' {
            if overflow {
                put(&mut tx, b"ERR\r\n");
            } else {
                // Strip the optional '\r' that precedes '\n'.
                let end = if len > 0 && line[len - 1] == b'\r' { len - 1 } else { len };
                handle(&mut tx, &line[..end]);
            }
            len = 0;
            overflow = false;
        } else if !overflow {
            if len < LINE_MAX {
                line[len] = b;
                len += 1;
            } else {
                overflow = true;
            }
        }
    }
}
