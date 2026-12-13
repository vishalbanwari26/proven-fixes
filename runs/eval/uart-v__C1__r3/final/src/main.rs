//! Command shell over USART2 (PA2 TX / PA3 RX, 115200 8N1) on the STM32F4 Discovery.
//!
//! Boot: prints `ready\r\n`. Then each `\r\n`-terminated command gets one reply line:
//!   `HELLO`            -> `HI`
//!   `MUL a b`          -> decimal product (a, b in 0..=1000)
//!   `SUM h1 .. hN`     -> 2-digit uppercase hex of the 8-bit sum (N in 1..=32)
//!   anything else      -> `ERR`
//!
//! RX is interrupt-driven: the USART2 ISR moves every received byte into a ring
//! buffer, so bytes that arrive while a reply is being transmitted are not lost.

#![no_main]
#![no_std]

use core::cell::UnsafeCell;
use core::fmt::Write as _;

use cortex_m::peripheral::NVIC;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac::{self, interrupt},
    prelude::*,
    rcc::Config,
    serial::{Rx, Serial},
};

/// Longest accepted line, excluding the `\n` terminator (a trailing `\r` counts toward it).
const LINE_CAP: usize = 128;
/// Ring buffer between the RX ISR and the main loop.
const RING_CAP: usize = 256;

/// Interior-mutable static shared between the ISR and `main`.
///
/// Every access happens either inside the ISR (which the main loop cannot preempt)
/// or inside `cortex_m::interrupt::free` in the main loop, so there is never
/// concurrent access on this single-core part.
struct Shared<T>(UnsafeCell<T>);

// SAFETY: see the access discipline described above.
unsafe impl<T> Sync for Shared<T> {}

impl<T> Shared<T> {
    const fn new(value: T) -> Self {
        Shared(UnsafeCell::new(value))
    }
}

struct Ring {
    buf: [u8; RING_CAP],
    head: usize,
    len: usize,
}

impl Ring {
    const fn new() -> Self {
        Ring {
            buf: [0; RING_CAP],
            head: 0,
            len: 0,
        }
    }

    /// Appends a byte. If the ring is full the byte is dropped.
    fn push(&mut self, byte: u8) {
        if self.len < RING_CAP {
            let idx = (self.head + self.len) % RING_CAP;
            self.buf[idx] = byte;
            self.len += 1;
        }
    }

    fn pop(&mut self) -> Option<u8> {
        if self.len == 0 {
            return None;
        }
        let byte = self.buf[self.head];
        self.head = (self.head + 1) % RING_CAP;
        self.len -= 1;
        Some(byte)
    }
}

static RING: Shared<Ring> = Shared::new(Ring::new());
static RX: Shared<Option<Rx<pac::USART2>>> = Shared::new(None);

#[interrupt]
fn USART2() {
    // SAFETY: only the ISR touches RX; the main loop never accesses it after setup.
    let rx = unsafe { &mut *RX.0.get() };
    if let Some(rx) = rx {
        // A successful read yields a byte. Errors (overrun, framing, ...) are cleared
        // by the HAL's read, so there is nothing else to do for them here.
        if let Ok(byte) = rx.read() {
            // SAFETY: the main loop accesses RING only inside a critical section.
            unsafe { (*RING.0.get()).push(byte) };
        }
    }
}

/// Result of one command line.
#[derive(Debug, PartialEq, Eq)]
enum Reply {
    Hi,
    Product(u32),
    Sum(u8),
    Err,
}

/// Parses a decimal number in 0..=1000 made only of ASCII digits.
fn parse_dec(tok: &[u8]) -> Option<u32> {
    if tok.is_empty() {
        return None;
    }
    let mut value: u32 = 0;
    for &c in tok {
        if !c.is_ascii_digit() {
            return None;
        }
        // value <= 1000 before this step, so value * 10 + 9 cannot overflow.
        value = value * 10 + u32::from(c - b'0');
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
    let hi = hex_val(tok[0])?;
    let lo = hex_val(tok[1])?;
    Some((hi << 4) | lo)
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Executes one command line (without its line terminator).
fn execute(line: &[u8]) -> Reply {
    // Tokens are separated by single spaces. Leading, trailing or doubled spaces
    // produce empty tokens, which every command rejects.
    let mut toks = line.split(|&c| c == b' ');
    match toks.next() {
        Some(t) if t == b"HELLO" => {
            if toks.next().is_none() {
                Reply::Hi
            } else {
                Reply::Err
            }
        }
        Some(t) if t == b"MUL" => {
            let a = toks.next().and_then(parse_dec);
            let b = toks.next().and_then(parse_dec);
            match (a, b, toks.next()) {
                (Some(a), Some(b), None) => Reply::Product(a * b),
                _ => Reply::Err,
            }
        }
        Some(t) if t == b"SUM" => {
            let mut sum: u8 = 0;
            let mut count = 0usize;
            for tok in toks {
                if count == 32 {
                    return Reply::Err;
                }
                match parse_hex_byte(tok) {
                    Some(byte) => {
                        sum = sum.wrapping_add(byte);
                        count += 1;
                    }
                    None => return Reply::Err,
                }
            }
            if count == 0 { Reply::Err } else { Reply::Sum(sum) }
        }
        _ => Reply::Err,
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

    let (mut tx, mut rx) = serial.split();

    // Start receiving interrupts before announcing readiness.
    rx.listen();
    // SAFETY: interrupts are not yet unmasked for USART2, so the ISR cannot run here.
    unsafe { *RX.0.get() = Some(rx) };
    // SAFETY: the handler above is the only USART2 handler and RX is initialised.
    unsafe { NVIC::unmask(pac::Interrupt::USART2) };

    let _ = write!(tx, "ready\r\n");

    let mut line = [0u8; LINE_CAP];
    let mut len = 0usize;
    let mut discarding = false;

    loop {
        let next = cortex_m::interrupt::free(|_| unsafe { (*RING.0.get()).pop() });
        let byte = match next {
            Some(b) => b,
            None => continue,
        };

        if discarding {
            // Skip the rest of an overlong line; its ERR was already sent.
            if byte == b'\n' {
                discarding = false;
            }
            continue;
        }

        if byte == b'\n' {
            let mut content = &line[..len];
            if let [rest @ .., b'\r'] = content {
                content = rest;
            }
            let _ = match execute(content) {
                Reply::Hi => write!(tx, "HI\r\n"),
                Reply::Product(p) => write!(tx, "{}\r\n", p),
                Reply::Sum(s) => write!(tx, "{:02X}\r\n", s),
                Reply::Err => write!(tx, "ERR\r\n"),
            };
            len = 0;
        } else if len < LINE_CAP {
            line[len] = byte;
            len += 1;
        } else {
            // Overflow: reply once now and discard the rest up to the next '\n'.
            let _ = write!(tx, "ERR\r\n");
            len = 0;
            discarding = true;
        }
    }
}
