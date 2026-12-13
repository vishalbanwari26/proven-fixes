//! Command shell over USART2 (PA2 TX / PA3 RX) on the STM32F4 Discovery.
//!
//! Protocol (each command is one line ending in `\r\n`, each reply is one line):
//!   `HELLO`          -> `HI`
//!   `MUL a b`        -> decimal product (a, b decimal, 0..=1000)
//!   `SUM h1 .. hn`   -> 8-bit sum (mod 256) as 2 uppercase hex digits (n = 1..=32 bytes)
//!   anything else    -> `ERR`
//!
//! RX is interrupt driven: the USART2 handler moves every received byte into a
//! ring buffer, so bytes that arrive while the main loop is busy transmitting a
//! reply are not lost to overrun (the F4 USART has no FIFO).

#![no_main]
#![no_std]

use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use cortex_m::peripheral::NVIC;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac::{self, interrupt},
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
};

/// Maximum bytes in one command line (including a trailing `\r`).
const LINE_MAX: usize = 128;
/// Ring buffer capacity; must be a power of two and larger than a typical burst.
const RING_SIZE: usize = 256;
/// Number of whitespace-separated tokens we keep; more than this is always invalid.
const MAX_TOKENS: usize = 40;

/// Ring buffer written only by the USART2 interrupt (producer)...
static RING: [AtomicU8; RING_SIZE] = [const { AtomicU8::new(0) }; RING_SIZE];
/// ...and `HEAD` is advanced only by the interrupt, `TAIL` only by the main loop.
static HEAD: AtomicUsize = AtomicUsize::new(0);
static TAIL: AtomicUsize = AtomicUsize::new(0);

#[interrupt]
fn USART2() {
    // Safety: the interrupt handler only touches the USART2 registers it owns
    // for receive; the HAL does not hold any state that conflicts with this.
    let usart = unsafe { &*pac::USART2::ptr() };
    // Reading SR before DR is the documented sequence that clears ORE.
    let sr = usart.sr().read();
    if sr.rxne().bit_is_set() {
        let byte = usart.dr().read().dr().bits() as u8;
        let head = HEAD.load(Ordering::Relaxed);
        let tail = TAIL.load(Ordering::Acquire);
        if head.wrapping_sub(tail) < RING_SIZE {
            RING[head % RING_SIZE].store(byte, Ordering::Relaxed);
            HEAD.store(head.wrapping_add(1), Ordering::Release);
        }
        // else: buffer full, byte dropped (cannot happen with the main loop keeping up)
    }
}

/// Pop one byte from the ring buffer, if any. Called only from the main loop.
fn pop() -> Option<u8> {
    let tail = TAIL.load(Ordering::Relaxed);
    let head = HEAD.load(Ordering::Acquire);
    if tail == head {
        return None;
    }
    let byte = RING[tail % RING_SIZE].load(Ordering::Relaxed);
    TAIL.store(tail.wrapping_add(1), Ordering::Release);
    Some(byte)
}

fn send(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    for &b in bytes {
        let _ = nb::block!(tx.write(b));
    }
}

fn parse_decimal(tok: &[u8]) -> Option<u32> {
    if tok.is_empty() {
        return None;
    }
    let mut value: u32 = 0;
    for &c in tok {
        if !c.is_ascii_digit() {
            return None;
        }
        value = value * 10 + u32::from(c - b'0');
        if value > 1000 {
            return None;
        }
    }
    Some(value)
}

fn hex_value(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn parse_hex_byte(tok: &[u8]) -> Option<u8> {
    if tok.len() != 2 {
        return None;
    }
    Some(hex_value(tok[0])? << 4 | hex_value(tok[1])?)
}

/// Write `value` in decimal into `out` (at least 10 bytes); returns the length.
fn write_decimal(mut value: u32, out: &mut [u8]) -> usize {
    let mut tmp = [0u8; 10];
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

/// Build the reply for one command line (without the trailing `\r\n`).
/// Returns the reply length written into `out`.
fn reply(line: &[u8], out: &mut [u8; 16]) -> usize {
    const ERR: &[u8] = b"ERR";
    let err = |out: &mut [u8; 16]| {
        out[..ERR.len()].copy_from_slice(ERR);
        ERR.len()
    };

    // Tokenize on single spaces. Empty tokens (double, leading or trailing
    // spaces) are kept, so they fail validation below.
    let mut toks: [&[u8]; MAX_TOKENS] = [&[]; MAX_TOKENS];
    let mut n = 0;
    for tok in line.split(|&c| c == b' ') {
        if n == MAX_TOKENS {
            return err(out);
        }
        toks[n] = tok;
        n += 1;
    }
    let toks = &toks[..n];

    match toks[0] {
        b"HELLO" => {
            if n != 1 {
                return err(out);
            }
            out[..2].copy_from_slice(b"HI");
            2
        }
        b"MUL" => {
            if n != 3 {
                return err(out);
            }
            let (Some(a), Some(b)) = (parse_decimal(toks[1]), parse_decimal(toks[2])) else {
                return err(out);
            };
            write_decimal(a * b, out)
        }
        b"SUM" => {
            // 1..=32 hex bytes after the command word.
            if !(2..=33).contains(&n) {
                return err(out);
            }
            let mut sum: u8 = 0;
            for tok in &toks[1..] {
                let Some(byte) = parse_hex_byte(tok) else {
                    return err(out);
                };
                sum = sum.wrapping_add(byte);
            }
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            out[0] = HEX[usize::from(sum >> 4)];
            out[1] = HEX[usize::from(sum & 0x0F)];
            2
        }
        _ => err(out),
    }
}

/// Line assembly state, fed one byte at a time.
struct LineState {
    buf: [u8; LINE_MAX],
    len: usize,
    /// Set after the buffer overflowed: bytes are dropped up to the next `\n`.
    discarding: bool,
}

impl LineState {
    const fn new() -> Self {
        Self {
            buf: [0; LINE_MAX],
            len: 0,
            discarding: false,
        }
    }

    fn feed(&mut self, byte: u8, tx: &mut Tx<pac::USART2>) {
        match byte {
            b'\n' => {
                if self.discarding {
                    self.discarding = false;
                    send(tx, b"ERR\r\n");
                } else {
                    // Strip one trailing '\r' (the line ending is \r\n).
                    let mut line = &self.buf[..self.len];
                    if let [rest @ .., b'\r'] = line {
                        line = rest;
                    }
                    let mut out = [0u8; 16];
                    let n = reply(line, &mut out);
                    send(tx, &out[..n]);
                    send(tx, b"\r\n");
                }
                self.len = 0;
            }
            _ if self.discarding => {}
            _ if self.len == LINE_MAX => {
                self.discarding = true;
                self.len = 0;
            }
            _ => {
                self.buf[self.len] = byte;
                self.len += 1;
            }
        }
    }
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
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();

    let (mut tx, _rx) = serial.split();

    // Enable the RXNE interrupt and let it reach the core, then announce readiness.
    // Safety: the USART2 handler is the only code that touches the RX side.
    unsafe {
        (*pac::USART2::ptr())
            .cr1()
            .modify(|_, w| w.rxneie().set_bit());
        NVIC::unmask(pac::Interrupt::USART2);
    }

    send(&mut tx, b"ready\r\n");

    let mut line = LineState::new();
    loop {
        while let Some(byte) = pop() {
            line.feed(byte, &mut tx);
        }
    }
}
