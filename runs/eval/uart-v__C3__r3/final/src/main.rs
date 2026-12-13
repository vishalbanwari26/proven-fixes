//! Small command shell over USART2 (PA2/PA3, 115200 8N1) on the STM32F4 Discovery.
//!
//! Receive path: the USART2 RXNE interrupt pushes every received byte into a
//! single-producer / single-consumer ring buffer, so bursts of back-to-back
//! commands are never lost while the main loop is busy sending a response.
//!
//! Commands (each line ends in `\r\n`, each answer is one line ending in `\r\n`):
//!   HELLO            -> HI
//!   MUL a b          -> a*b in decimal (a, b: decimal, 0..=1000)
//!   SUM h1 .. hn     -> 8-bit sum of the bytes (1..=32 two-digit hex values), 2 uppercase hex digits
//!   anything else    -> ERR

#![no_main]
#![no_std]

use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{interrupt, pac, prelude::*, rcc::Config, serial::Serial};

/// Size of the receive ring buffer (power of two so index wrap is simple).
const RX_CAP: usize = 256;
/// Maximum length of one command line, excluding the terminating `\n`.
const LINE_CAP: usize = 128;

static RX_BUF: [AtomicU8; RX_CAP] = [const { AtomicU8::new(0) }; RX_CAP];
/// Total bytes written by the ISR (wrapping counter).
static RX_HEAD: AtomicUsize = AtomicUsize::new(0);
/// Total bytes consumed by the main loop (wrapping counter).
static RX_TAIL: AtomicUsize = AtomicUsize::new(0);

/// Called from the ISR only. Drops the byte if the buffer is full.
fn rx_push(byte: u8) {
    let head = RX_HEAD.load(Ordering::Relaxed);
    let tail = RX_TAIL.load(Ordering::Acquire);
    if head.wrapping_sub(tail) >= RX_CAP {
        return;
    }
    RX_BUF[head % RX_CAP].store(byte, Ordering::Relaxed);
    RX_HEAD.store(head.wrapping_add(1), Ordering::Release);
}

/// Called from the main loop only.
fn rx_pop() -> Option<u8> {
    let tail = RX_TAIL.load(Ordering::Relaxed);
    let head = RX_HEAD.load(Ordering::Acquire);
    if tail == head {
        return None;
    }
    let byte = RX_BUF[tail % RX_CAP].load(Ordering::Relaxed);
    RX_TAIL.store(tail.wrapping_add(1), Ordering::Release);
    Some(byte)
}

#[interrupt]
fn USART2() {
    let usart = unsafe { &*pac::USART2::ptr() };
    // Reading SR and then DR clears RXNE (and any overrun condition).
    let sr = usart.sr().read();
    let data = usart.dr().read().dr().bits();
    if sr.rxne().bit_is_set() {
        rx_push(data as u8);
    }
}

/// Parses a non-empty run of ASCII decimal digits with value 0..=1000.
fn parse_dec(tok: &[u8]) -> Option<u32> {
    if tok.is_empty() {
        return None;
    }
    let mut value: u32 = 0;
    for &c in tok {
        if !c.is_ascii_digit() {
            return None;
        }
        value = value * 10 + (c - b'0') as u32;
        if value > 1000 {
            return None;
        }
    }
    Some(value)
}

/// Parses exactly two hex digits (either case) into a byte.
fn parse_hex_byte(tok: &[u8]) -> Option<u8> {
    if tok.len() != 2 {
        return None;
    }
    let hi = hex_nibble(tok[0])?;
    let lo = hex_nibble(tok[1])?;
    Some((hi << 4) | lo)
}

fn hex_nibble(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn hex_upper_digit(v: u8) -> u8 {
    match v {
        0..=9 => b'0' + v,
        _ => b'A' + (v - 10),
    }
}

/// Writes `value` in decimal into `out` (no leading zeros). Returns the length.
fn fmt_dec(mut value: u32, out: &mut [u8; 8]) -> usize {
    let mut tmp = [0u8; 8];
    let mut n = 0;
    loop {
        tmp[n] = b'0' + (value % 10) as u8;
        n += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    for i in 0..n {
        out[i] = tmp[n - 1 - i];
    }
    n
}

/// Handles one command line (without its line terminator).
/// Writes the response body into `out` and returns its length, or `None` for `ERR`.
fn handle(line: &[u8], out: &mut [u8; 8]) -> Option<usize> {
    let mut toks = line.split(|&c| c == b' ');
    let cmd = toks.next()?;
    match cmd {
        b"HELLO" => {
            if toks.next().is_some() {
                return None;
            }
            out[0] = b'H';
            out[1] = b'I';
            Some(2)
        }
        b"MUL" => {
            let a = parse_dec(toks.next()?)?;
            let b = parse_dec(toks.next()?)?;
            if toks.next().is_some() {
                return None;
            }
            Some(fmt_dec(a * b, out))
        }
        b"SUM" => {
            let mut sum: u8 = 0;
            let mut count = 0usize;
            for tok in toks {
                let v = parse_hex_byte(tok)?;
                sum = sum.wrapping_add(v);
                count += 1;
                if count > 32 {
                    return None;
                }
            }
            if count == 0 {
                return None;
            }
            out[0] = hex_upper_digit(sum >> 4);
            out[1] = hex_upper_digit(sum & 0x0F);
            Some(2)
        }
        _ => None,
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

    let (mut tx, _rx) = serial.split();

    // Start receiving before announcing readiness so nothing sent after `ready` is missed.
    {
        let usart = unsafe { &*pac::USART2::ptr() };
        usart.cr1().modify(|_, w| w.rxneie().set_bit());
    }
    unsafe { cortex_m::peripheral::NVIC::unmask(interrupt::USART2) };

    let mut send = |bytes: &[u8]| {
        for &b in bytes {
            let _ = nb::block!(tx.write(b));
        }
    };

    send(b"ready\r\n");

    let mut line = [0u8; LINE_CAP];
    let mut len = 0usize;
    let mut overflow = false;
    let mut resp = [0u8; 8];

    loop {
        let Some(byte) = rx_pop() else {
            continue;
        };

        if byte == b'\n' {
            let mut body: &[u8] = &line[..len];
            if let Some((&b'\r', rest)) = body.split_last() {
                body = rest;
            }

            let result = if overflow {
                None
            } else {
                handle(body, &mut resp)
            };

            match result {
                Some(n) => {
                    send(&resp[..n]);
                    send(b"\r\n");
                }
                None => send(b"ERR\r\n"),
            }

            len = 0;
            overflow = false;
        } else if len < LINE_CAP {
            line[len] = byte;
            len += 1;
        } else {
            overflow = true;
        }
    }
}
