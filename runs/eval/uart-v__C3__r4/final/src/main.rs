//! Small command shell over USART2 (PA2/PA3) on the STM32F4 Discovery.
//!
//! Received bytes are collected in an interrupt (RXNE) into a ring buffer so
//! that back-to-back commands are never lost while the main loop is busy
//! writing a response.

#![no_main]
#![no_std]

use core::sync::atomic::{AtomicU8, Ordering};

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{interrupt, pac, prelude::*, rcc::Config, serial::Serial};

const RX_CAP: usize = 256; // indices are u8, so the buffer wraps naturally
static RX_BUF: [AtomicU8; RX_CAP] = [const { AtomicU8::new(0) }; RX_CAP];
static RX_HEAD: AtomicU8 = AtomicU8::new(0); // written only by the ISR
static RX_TAIL: AtomicU8 = AtomicU8::new(0); // written only by main

/// Pushes one received byte; drops it if the ring is full.
fn rx_push(b: u8) {
    let head = RX_HEAD.load(Ordering::Relaxed);
    let tail = RX_TAIL.load(Ordering::Acquire);
    let next = head.wrapping_add(1);
    if next != tail {
        RX_BUF[head as usize].store(b, Ordering::Relaxed);
        RX_HEAD.store(next, Ordering::Release);
    }
}

/// Pops one received byte, if any.
fn rx_pop() -> Option<u8> {
    let tail = RX_TAIL.load(Ordering::Relaxed);
    let head = RX_HEAD.load(Ordering::Acquire);
    if tail == head {
        return None;
    }
    let b = RX_BUF[tail as usize].load(Ordering::Relaxed);
    RX_TAIL.store(tail.wrapping_add(1), Ordering::Release);
    Some(b)
}

#[interrupt]
fn USART2() {
    let usart = unsafe { &*pac::USART2::ptr() };
    let sr = usart.sr().read();
    // Reading DR clears RXNE, and reading SR followed by DR clears ORE/FE/NE.
    if sr.ore().bit_is_set() || sr.rxne().bit_is_set() {
        let b = usart.dr().read().dr().bits() as u8;
        if sr.rxne().bit_is_set() {
            rx_push(b);
        }
    }
}

fn copy_into(out: &mut [u8], s: &[u8]) -> usize {
    out[..s.len()].copy_from_slice(s);
    s.len()
}

fn put_dec(out: &mut [u8], mut v: u32) -> usize {
    let mut tmp = [0u8; 10];
    let mut i = tmp.len();
    loop {
        i -= 1;
        tmp[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    copy_into(out, &tmp[i..])
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'A'..=b'F' => Some(c - b'A' + 10),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    }
}

/// Decimal number in 0..=1000 (leading zeros allowed, digits only).
fn parse_operand(s: &[u8]) -> Option<u32> {
    if s.is_empty() {
        return None;
    }
    let mut v: u32 = 0;
    for &c in s {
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

/// Executes one command line (without the trailing "\n"; a trailing "\r" is
/// tolerated). Writes the reply text (without line ending) into `out` and
/// returns its length.
fn handle(line: &[u8], out: &mut [u8]) -> usize {
    let line = match line.last() {
        Some(b'\r') => &line[..line.len() - 1],
        _ => line,
    };
    let mut parts = line.split(|&c| c == b' ');
    let cmd = parts.next().unwrap_or(&[]);

    if cmd == b"HELLO" {
        if parts.next().is_none() {
            return copy_into(out, b"HI");
        }
    } else if cmd == b"MUL" {
        let a = parts.next().and_then(parse_operand);
        let b = parts.next().and_then(parse_operand);
        if let (Some(a), Some(b), None) = (a, b, parts.next()) {
            return put_dec(out, a * b);
        }
    } else if cmd == b"SUM" {
        let mut sum: u8 = 0;
        let mut count: usize = 0;
        let mut ok = true;
        for tok in parts {
            if tok.len() != 2 {
                ok = false;
                break;
            }
            match (hex_val(tok[0]), hex_val(tok[1])) {
                (Some(h), Some(l)) => {
                    sum = sum.wrapping_add((h << 4) | l);
                    count += 1;
                }
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if ok && (1..=32).contains(&count) {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out[0] = HEX[(sum >> 4) as usize];
            out[1] = HEX[(sum & 0x0F) as usize];
            return 2;
        }
    }
    copy_into(out, b"ERR")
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

    // Enable the RXNE interrupt and unmask USART2 in the NVIC.
    {
        let usart = unsafe { &*pac::USART2::ptr() };
        usart.cr1().modify(|_, w| w.rxneie().set_bit());
    }
    unsafe { cortex_m::peripheral::NVIC::unmask(pac::Interrupt::USART2) };

    let mut send = |s: &[u8]| {
        for &b in s {
            let _ = nb::block!(tx.write(b));
        }
    };

    send(b"ready\r\n");

    let mut line = [0u8; 128]; // longest valid line ("SUM" + 32 bytes) is 100
    let mut len = 0usize;
    let mut overflow = false;
    let mut out = [0u8; 16];

    loop {
        let Some(b) = rx_pop() else {
            continue;
        };
        if b == b'\n' {
            let n = if overflow {
                copy_into(&mut out, b"ERR")
            } else {
                handle(&line[..len], &mut out)
            };
            send(&out[..n]);
            send(b"\r\n");
            len = 0;
            overflow = false;
        } else if len < line.len() {
            line[len] = b;
            len += 1;
        } else {
            overflow = true;
        }
    }
}
