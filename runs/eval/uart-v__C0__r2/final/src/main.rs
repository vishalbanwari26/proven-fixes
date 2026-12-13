//! Small command shell over USART2 (PA2/PA3, 115200 8N1) on the STM32F4 Discovery.
//!
//! Commands (each line ends in `\r\n`, one reply line per command):
//!   HELLO            -> HI
//!   MUL a b          -> a*b in decimal (a, b: decimal, 0..=1000)
//!   SUM h1 h2 ...    -> 8-bit sum of the bytes (1..=32 two-digit hex bytes), as 2 uppercase hex digits
//!   anything else    -> ERR
//!
//! Receive is interrupt driven (RXNE -> ring buffer) so that a burst of back-to-back
//! commands is not lost while a reply is being transmitted. The main loop drains the
//! ring buffer, assembles lines and sends replies.

#![no_main]
#![no_std]

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicUsize, Ordering};

use cortex_m::peripheral::NVIC;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac::{self, interrupt},
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
};

/// Capacity of the receive ring buffer (must be a power of two for cheap wrap-around).
const RX_CAP: usize = 256;
/// Maximum length of one command line, without the terminating `\r\n`.
/// Longest valid line is `SUM` + 32 * " FF" = 99 bytes.
const LINE_CAP: usize = 128;

/// Single-producer (USART2 ISR) / single-consumer (main loop) byte ring buffer.
struct RxRing {
    buf: UnsafeCell<[u8; RX_CAP]>,
    /// Next slot to write. Owned by the ISR.
    head: AtomicUsize,
    /// Next slot to read. Owned by the main loop.
    tail: AtomicUsize,
}

// SAFETY: the ISR is the only writer of `buf[head]` and `head`, the main loop is the
// only writer of `tail`; each side only reads slots the other side has published.
unsafe impl Sync for RxRing {}

static RX: RxRing = RxRing {
    buf: UnsafeCell::new([0; RX_CAP]),
    head: AtomicUsize::new(0),
    tail: AtomicUsize::new(0),
};

impl RxRing {
    /// Called from the ISR only. Drops the byte if the buffer is full.
    fn push(&self, byte: u8) {
        let head = self.head.load(Ordering::Relaxed);
        let tail = self.tail.load(Ordering::Acquire);
        if head.wrapping_sub(tail) >= RX_CAP {
            return;
        }
        // SAFETY: slot `head` is not readable by the consumer until `head` is published below.
        unsafe { (*self.buf.get())[head % RX_CAP] = byte };
        self.head.store(head.wrapping_add(1), Ordering::Release);
    }

    /// Called from the main loop only.
    fn pop(&self) -> Option<u8> {
        let tail = self.tail.load(Ordering::Relaxed);
        let head = self.head.load(Ordering::Acquire);
        if tail == head {
            return None;
        }
        // SAFETY: the producer has published slot `tail` (head > tail) and won't touch it again
        // until the consumer advances `tail`.
        let byte = unsafe { (*self.buf.get())[tail % RX_CAP] };
        self.tail.store(tail.wrapping_add(1), Ordering::Release);
        Some(byte)
    }
}

/// A short reply without its line terminator.
#[derive(Clone, Copy)]
struct Out {
    buf: [u8; 16],
    len: usize,
}

impl Out {
    fn from_slice(s: &[u8]) -> Out {
        let mut out = Out {
            buf: [0; 16],
            len: s.len(),
        };
        out.buf[..s.len()].copy_from_slice(s);
        out
    }
}

#[interrupt]
#[allow(non_snake_case)]
fn USART2() {
    // SAFETY: the register block is only accessed through this handler for reception;
    // the main loop touches USART2 only to transmit.
    let usart = unsafe { &*pac::USART2::ptr() };
    let sr = usart.sr().read();
    if sr.rxne().bit_is_set() {
        // Reading DR clears RXNE (and ORE, after SR was read above).
        let byte = usart.dr().read().dr().bits() as u8;
        if !(sr.fe().bit_is_set() || sr.pe().bit_is_set()) {
            RX.push(byte);
        }
    }
}

fn put(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    for &b in bytes {
        let _ = nb::block!(tx.write(b));
    }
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

/// Decimal number in 0..=1000.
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

fn dec_out(mut value: u32) -> Out {
    let mut tmp = [0u8; 10];
    let mut i = tmp.len();
    loop {
        i -= 1;
        tmp[i] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    Out::from_slice(&tmp[i..])
}

fn hex_out(value: u8) -> Out {
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    Out::from_slice(&[HEX[(value >> 4) as usize], HEX[(value & 0xF) as usize]])
}

/// Parses one command line (without `\r\n`). `None` means ERR.
fn process(line: &[u8]) -> Option<Out> {
    if line == b"HELLO" {
        return Some(Out::from_slice(b"HI"));
    }

    // Tokens are separated by single spaces; empty tokens make the line invalid.
    let mut toks = line.split(|&c| c == b' ');
    let cmd = toks.next()?;
    if cmd == b"MUL" {
        let a = parse_dec(toks.next()?)?;
        let b = parse_dec(toks.next()?)?;
        if toks.next().is_some() {
            return None;
        }
        Some(dec_out(a * b))
    } else if cmd == b"SUM" {
        let mut sum: u8 = 0;
        let mut count = 0usize;
        for tok in toks {
            if count == 32 {
                return None;
            }
            sum = sum.wrapping_add(parse_hex_byte(tok)?);
            count += 1;
        }
        if count == 0 {
            return None;
        }
        Some(hex_out(sum))
    } else {
        None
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

    // Enable the RX-not-empty interrupt and let the USART2 handler fill RX.
    // SAFETY: setup happens before the interrupt is unmasked, so there is no concurrent access.
    unsafe {
        (*pac::USART2::ptr()).cr1().modify(|_, w| w.rxneie().set_bit());
        NVIC::unmask(pac::Interrupt::USART2);
    }

    put(&mut tx, b"ready\r\n");

    let mut line = [0u8; LINE_CAP];
    let mut len = 0usize;
    let mut overflow = false;

    loop {
        let Some(byte) = RX.pop() else {
            cortex_m::asm::wfi();
            continue;
        };

        if byte == b'\n' {
            let reply = if overflow {
                Out::from_slice(b"ERR")
            } else {
                let end = if len > 0 && line[len - 1] == b'\r' {
                    len - 1
                } else {
                    len
                };
                process(&line[..end]).unwrap_or(Out::from_slice(b"ERR"))
            };
            put(&mut tx, &reply.buf[..reply.len]);
            put(&mut tx, b"\r\n");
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
