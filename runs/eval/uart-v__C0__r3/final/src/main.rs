//! Small command shell over USART2 (PA2/PA3) at 115200 baud on the STM32F4 Discovery.
//!
//! The main loop polls both directions without ever blocking: it sends one pending
//! reply byte when the transmitter is free and reads one received byte when available.
//! Replies go into a ring buffer, so a burst of commands never stalls reception
//! while a reply is being shifted out (which would otherwise cause overrun errors).

#![no_main]
#![no_std]

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac,
    prelude::*,
    rcc::Config,
    serial::{Config as SerialConfig, Serial},
};

/// Longest accepted command line, not counting the terminating CR/LF.
/// The longest valid line ("SUM" + 32 two-digit bytes) is 99 characters.
const LINE_MAX: usize = 128;
/// Capacity of the reply ring buffer in bytes.
const OUT_CAP: usize = 1024;
/// "SUM" plus up to 32 byte arguments.
const MAX_TOKENS: usize = 33;

/// FIFO of reply bytes waiting to be transmitted.
struct Ring {
    buf: [u8; OUT_CAP],
    head: usize,
    len: usize,
}

impl Ring {
    const fn new() -> Self {
        Ring {
            buf: [0; OUT_CAP],
            head: 0,
            len: 0,
        }
    }

    fn push(&mut self, b: u8) {
        if self.len < OUT_CAP {
            let idx = (self.head + self.len) % OUT_CAP;
            self.buf[idx] = b;
            self.len += 1;
        }
    }

    fn push_all(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.push(b);
        }
    }

    fn peek(&self) -> Option<u8> {
        if self.len == 0 {
            None
        } else {
            Some(self.buf[self.head])
        }
    }

    fn pop(&mut self) {
        if self.len > 0 {
            self.head = (self.head + 1) % OUT_CAP;
            self.len -= 1;
        }
    }
}

/// Accumulates received bytes into one command line.
struct Line {
    buf: [u8; LINE_MAX],
    len: usize,
    overflow: bool,
}

impl Line {
    const fn new() -> Self {
        Line {
            buf: [0; LINE_MAX],
            len: 0,
            overflow: false,
        }
    }

    /// Feeds one received byte. On `\n` the line (minus a trailing `\r`) is handled.
    fn feed(&mut self, b: u8, out: &mut Ring) {
        if b == b'\n' {
            if self.overflow {
                out.push_all(b"ERR\r\n");
            } else {
                let mut line = &self.buf[..self.len];
                if let [rest @ .., b'\r'] = line {
                    line = rest;
                }
                handle(line, out);
            }
            self.len = 0;
            self.overflow = false;
        } else if self.overflow {
            // Line already too long: discard bytes until the newline.
        } else if self.len < LINE_MAX {
            self.buf[self.len] = b;
            self.len += 1;
        } else {
            self.overflow = true;
        }
    }
}

/// Executes one command line (without its line terminator) and queues the reply.
fn handle(line: &[u8], out: &mut Ring) {
    if line == b"HELLO" {
        out.push_all(b"HI\r\n");
        return;
    }

    // Split on single spaces. Empty tokens (double spaces, leading/trailing space) are invalid.
    let mut toks: [&[u8]; MAX_TOKENS] = [&[]; MAX_TOKENS];
    let mut n = 0;
    for tok in line.split(|&c| c == b' ') {
        if n == MAX_TOKENS {
            out.push_all(b"ERR\r\n");
            return;
        }
        toks[n] = tok;
        n += 1;
    }
    let toks = &toks[..n];

    if toks[0] == b"MUL" && n == 3 {
        match (parse_dec(toks[1]), parse_dec(toks[2])) {
            (Some(a), Some(b)) => {
                let mut digits = [0u8; 10];
                let len = fmt_dec(a * b, &mut digits);
                out.push_all(&digits[..len]);
                out.push_all(b"\r\n");
            }
            _ => out.push_all(b"ERR\r\n"),
        }
    } else if toks[0] == b"SUM" && n >= 2 {
        let mut sum: u8 = 0;
        let mut valid = true;
        for tok in &toks[1..] {
            match parse_hex_byte(tok) {
                Some(v) => sum = sum.wrapping_add(v),
                None => {
                    valid = false;
                    break;
                }
            }
        }
        if valid {
            out.push_all(&hex_upper(sum));
            out.push_all(b"\r\n");
        } else {
            out.push_all(b"ERR\r\n");
        }
    } else {
        out.push_all(b"ERR\r\n");
    }
}

/// Parses a decimal number in the range 0..=1000.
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
        if v > 1000 {
            return None;
        }
    }
    Some(v)
}

/// Writes `v` in decimal into `buf` and returns the number of digits.
fn fmt_dec(mut v: u32, buf: &mut [u8; 10]) -> usize {
    let mut tmp = [0u8; 10];
    let mut n = 0;
    loop {
        tmp[n] = b'0' + (v % 10) as u8;
        n += 1;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    for i in 0..n {
        buf[i] = tmp[n - 1 - i];
    }
    n
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Parses exactly two hex digits into a byte.
fn parse_hex_byte(tok: &[u8]) -> Option<u8> {
    if tok.len() != 2 {
        return None;
    }
    Some((hex_val(tok[0])? << 4) | hex_val(tok[1])?)
}

/// Formats a byte as two uppercase hex digits.
fn hex_upper(v: u8) -> [u8; 2] {
    const DIGITS: &[u8; 16] = b"0123456789ABCDEF";
    [DIGITS[(v >> 4) as usize], DIGITS[(v & 0x0F) as usize]]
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

    let mut out = Ring::new();
    let mut line = Line::new();
    out.push_all(b"ready\r\n");

    loop {
        // Transmit: send the next queued reply byte if the transmitter is free.
        if let Some(b) = out.peek() {
            if tx.write(b).is_ok() {
                out.pop();
            }
        }
        // Receive: take one byte if one has arrived. Never blocks.
        if let Ok(b) = rx.read() {
            line.feed(b, &mut out);
        }
    }
}
