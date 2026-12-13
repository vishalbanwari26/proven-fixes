//! Small command shell over USART2 (PA2/PA3, 115200 8N1) on the STM32F4 Discovery.
//!
//! Protocol (each command and each reply is one line ending in `\r\n`):
//!   PING             -> PONG
//!   ADD a b          -> a + b in decimal (a, b: decimal, 0..=1000000)
//!   CRC h1 .. hn     -> CRC-16/MODBUS of the bytes, 4 uppercase hex digits (1..=32 bytes)
//!   anything else    -> ERR
//!
//! Received bytes are collected by the USART2 RXNE interrupt into a ring buffer, so
//! commands that arrive back to back (or while a reply is being transmitted) are not lost.

#![no_main]
#![no_std]

use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac::{self, interrupt},
    prelude::*,
    rcc::Config,
    serial::{Rx, RxListen, Serial, Tx},
};

/// Capacity of the receive ring buffer (power of two). Sized so that a burst of several
/// full-length lines delivered at once is not truncated before the main loop drains it.
const RX_CAP: usize = 1024;
/// Longest accepted command line, excluding the terminating `\n`.
const LINE_MAX: usize = 128;
/// `CRC` plus 32 data bytes is the longest valid token list.
const MAX_TOKENS: usize = 33;
/// Largest operand accepted by `ADD`.
const ADD_MAX: u32 = 1_000_000;

// ---------------------------------------------------------------------------
// Receive ring buffer: single producer (USART2 ISR), single consumer (main loop).
// ---------------------------------------------------------------------------

static RX_BUF: [AtomicU8; RX_CAP] = [const { AtomicU8::new(0) }; RX_CAP];
/// Next write index; only written by the ISR.
static RX_HEAD: AtomicUsize = AtomicUsize::new(0);
/// Next read index; only written by the main loop.
static RX_TAIL: AtomicUsize = AtomicUsize::new(0);

/// Called from the ISR. Drops the byte if the buffer is full.
fn rx_push(byte: u8) {
    let head = RX_HEAD.load(Ordering::Relaxed);
    let tail = RX_TAIL.load(Ordering::Acquire);
    if head.wrapping_sub(tail) >= RX_CAP {
        return;
    }
    RX_BUF[head % RX_CAP].store(byte, Ordering::Relaxed);
    RX_HEAD.store(head.wrapping_add(1), Ordering::Release);
}

/// Called from the main loop. Returns the next received byte, if any.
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
    loop {
        let sr = usart.sr().read();
        if sr.rxne().bit_is_set() {
            // Reading DR also clears RXNE (and ORE, if set).
            let byte = usart.dr().read().dr().bits() as u8;
            rx_push(byte);
        } else if sr.ore().bit_is_set() {
            // Overrun without new data: read DR to clear ORE, discard the byte.
            let _ = usart.dr().read();
        } else {
            break;
        }
    }
}

// ---------------------------------------------------------------------------
// Command parsing and execution.
// ---------------------------------------------------------------------------

enum Reply {
    Pong,
    Err,
    Num(u32),
    Crc(u16),
}

/// Splits on single spaces. Empty tokens (leading, trailing or doubled spaces, or an
/// empty line) and more than `MAX_TOKENS` tokens are rejected.
fn split_tokens<'a>(line: &'a [u8], out: &mut [&'a [u8]; MAX_TOKENS]) -> Option<usize> {
    let mut n = 0;
    let mut start = 0;
    for i in 0..=line.len() {
        if i == line.len() || line[i] == b' ' {
            let tok = &line[start..i];
            if tok.is_empty() || n == MAX_TOKENS {
                return None;
            }
            out[n] = tok;
            n += 1;
            start = i + 1;
        }
    }
    Some(n)
}

/// Decimal number in 0..=ADD_MAX, digits only.
fn parse_dec(tok: &[u8]) -> Option<u32> {
    if tok.is_empty() {
        return None;
    }
    let mut v: u32 = 0;
    for &c in tok {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + (c - b'0') as u32;
        if v > ADD_MAX {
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

/// Exactly two hex digits.
fn parse_hex_byte(tok: &[u8]) -> Option<u8> {
    if tok.len() != 2 {
        return None;
    }
    Some((hex_val(tok[0])? << 4) | hex_val(tok[1])?)
}

/// CRC-16/MODBUS: reflected polynomial 0xA001, init 0xFFFF, no final XOR.
fn crc16_modbus_update(mut crc: u16, byte: u8) -> u16 {
    crc ^= byte as u16;
    for _ in 0..8 {
        if crc & 1 != 0 {
            crc = (crc >> 1) ^ 0xA001;
        } else {
            crc >>= 1;
        }
    }
    crc
}

fn run_command(line: &[u8]) -> Option<Reply> {
    let mut toks: [&[u8]; MAX_TOKENS] = [&[]; MAX_TOKENS];
    let n = split_tokens(line, &mut toks)?;

    match toks[0] {
        b"PING" if n == 1 => Some(Reply::Pong),
        b"ADD" if n == 3 => {
            let a = parse_dec(toks[1])?;
            let b = parse_dec(toks[2])?;
            Some(Reply::Num(a + b))
        }
        b"CRC" if n >= 2 => {
            let mut crc: u16 = 0xFFFF;
            for tok in &toks[1..n] {
                let byte = parse_hex_byte(tok)?;
                crc = crc16_modbus_update(crc, byte);
            }
            Some(Reply::Crc(crc))
        }
        _ => None,
    }
}

fn execute(line: &[u8]) -> Reply {
    run_command(line).unwrap_or(Reply::Err)
}

// ---------------------------------------------------------------------------
// Transmit helpers.
// ---------------------------------------------------------------------------

fn write_bytes(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    for &b in bytes {
        let _ = nb::block!(tx.write(b));
    }
}

fn write_reply(tx: &mut Tx<pac::USART2>, reply: Reply) {
    match reply {
        Reply::Pong => write_bytes(tx, b"PONG\r\n"),
        Reply::Err => write_bytes(tx, b"ERR\r\n"),
        Reply::Num(v) => {
            let mut buf = [0u8; 12];
            let mut i = buf.len();
            let mut v = v;
            loop {
                i -= 1;
                buf[i] = b'0' + (v % 10) as u8;
                v /= 10;
                if v == 0 {
                    break;
                }
            }
            write_bytes(tx, &buf[i..]);
            write_bytes(tx, b"\r\n");
        }
        Reply::Crc(crc) => {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            let mut buf = [0u8; 6];
            for (k, digit) in buf.iter_mut().take(4).enumerate() {
                let shift = 12 - 4 * k;
                *digit = HEX[((crc >> shift) & 0xF) as usize];
            }
            buf[4] = b'\r';
            buf[5] = b'\n';
            write_bytes(tx, &buf);
        }
    }
}

// ---------------------------------------------------------------------------
// Main.
// ---------------------------------------------------------------------------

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
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();

    let (mut tx, mut rx): (Tx<pac::USART2>, Rx<pac::USART2>) = serial.split();

    // Receive bytes via interrupt so bursts are buffered while we are busy transmitting.
    rx.listen();
    unsafe { cortex_m::peripheral::NVIC::unmask(pac::Interrupt::USART2) };

    write_bytes(&mut tx, b"ready\r\n");

    let mut line = [0u8; LINE_MAX];
    let mut len = 0usize;
    let mut overflow = false;

    loop {
        let Some(byte) = rx_pop() else {
            continue;
        };

        if byte == b'\n' {
            if overflow {
                write_reply(&mut tx, Reply::Err);
            } else {
                let mut content = &line[..len];
                if let [rest @ .., b'\r'] = content {
                    content = rest;
                }
                let reply = execute(content);
                write_reply(&mut tx, reply);
            }
            len = 0;
            overflow = false;
        } else if overflow {
            // Discard until the end of the line.
        } else if len < LINE_MAX {
            line[len] = byte;
            len += 1;
        } else {
            overflow = true;
        }
    }
}
