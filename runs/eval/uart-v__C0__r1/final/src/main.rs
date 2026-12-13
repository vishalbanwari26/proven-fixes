//! Small command shell over USART2 (PA2/PA3, 115200 8N1) on the STM32F4 Discovery.
//!
//! Received bytes are collected by the USART2 RXNE interrupt into a ring buffer,
//! so commands that arrive back to back (including while a response is being
//! transmitted) are not lost. The main loop assembles lines and answers them.
//!
//! Commands (each line ends in `\r\n`, one response line per command):
//!   HELLO            -> HI
//!   MUL a b          -> a*b in decimal (a, b are decimal numbers up to 1000)
//!   SUM h1 h2 ...    -> 8-bit sum of 1..=32 two-digit hex bytes, as 2 uppercase hex digits
//!   anything else    -> ERR

#![no_main]
#![no_std]

use core::cell::RefCell;

use cortex_m::interrupt::{self as cs, Mutex};
use cortex_m_rt::entry;
use nb::Error as NbError;
use panic_halt as _;
use stm32f4xx_hal::{
    pac::{self, interrupt},
    prelude::*,
    rcc::Config,
    serial::{Rx, Serial, Tx},
};

/// Capacity of the interrupt-fed receive ring buffer, in bytes.
const RX_CAP: usize = 256;
/// Maximum length of one command line (longest valid: `SUM` with 32 bytes, ~100 chars).
const LINE_CAP: usize = 128;
/// Upper bound for MUL operands.
const MUL_MAX: u32 = 1000;
/// Maximum number of bytes for SUM.
const SUM_MAX: usize = 32;

struct Ring {
    buf: [u8; RX_CAP],
    head: usize,
    tail: usize,
    len: usize,
}

impl Ring {
    const fn new() -> Self {
        Ring {
            buf: [0; RX_CAP],
            head: 0,
            tail: 0,
            len: 0,
        }
    }

    /// Pushes a byte; returns false (dropping it) if the buffer is full.
    fn push(&mut self, b: u8) -> bool {
        if self.len == RX_CAP {
            return false;
        }
        self.buf[self.tail] = b;
        self.tail = (self.tail + 1) % RX_CAP;
        self.len += 1;
        true
    }

    fn pop(&mut self) -> Option<u8> {
        if self.len == 0 {
            return None;
        }
        let b = self.buf[self.head];
        self.head = (self.head + 1) % RX_CAP;
        self.len -= 1;
        Some(b)
    }
}

static RX_RING: Mutex<RefCell<Ring>> = Mutex::new(RefCell::new(Ring::new()));
static RX_DEV: Mutex<RefCell<Option<Rx<pac::USART2>>>> = Mutex::new(RefCell::new(None));

/// USART2 receive interrupt: move every available byte into the ring buffer.
#[interrupt]
fn USART2() {
    cs::free(|cs| {
        let mut dev = RX_DEV.borrow(cs).borrow_mut();
        let mut ring = RX_RING.borrow(cs).borrow_mut();
        if let Some(rx) = dev.as_mut() {
            loop {
                match rx.read() {
                    Ok(b) => {
                        // A full ring drops the byte; the main loop drains it quickly.
                        let _ = ring.push(b);
                    }
                    Err(NbError::WouldBlock) => break,
                    Err(NbError::Other(_)) => break,
                }
            }
        }
    });
}

/// Blocks until a received byte is available in the ring buffer.
fn next_byte() -> u8 {
    loop {
        if let Some(b) = cs::free(|cs| RX_RING.borrow(cs).borrow_mut().pop()) {
            return b;
        }
        cortex_m::asm::wfi();
    }
}

fn put(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    for &b in bytes {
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

/// Parses a decimal number in `0..=MUL_MAX`. Rejects empty strings, non-digits and overflow.
fn parse_operand(s: &[u8]) -> Option<u32> {
    if s.is_empty() {
        return None;
    }
    let mut v: u32 = 0;
    for &c in s {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + u32::from(c - b'0');
        if v > MUL_MAX {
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

fn hex_upper(n: u8) -> u8 {
    match n {
        0..=9 => b'0' + n,
        _ => b'A' + (n - 10),
    }
}

/// `MUL a b`: exactly two operands separated by one space.
fn cmd_mul(tx: &mut Tx<pac::USART2>, args: &[u8]) {
    let Some(sp) = args.iter().position(|&c| c == b' ') else {
        return put(tx, b"ERR\r\n");
    };
    let (a, b) = (&args[..sp], &args[sp + 1..]);
    match (parse_operand(a), parse_operand(b)) {
        (Some(a), Some(b)) => {
            put_dec(tx, a * b);
            put(tx, b"\r\n");
        }
        _ => put(tx, b"ERR\r\n"),
    }
}

/// `SUM h1 ... hn`: 1..=32 two-digit hex bytes; reply is their sum mod 256 as 2 uppercase hex digits.
fn cmd_sum(tx: &mut Tx<pac::USART2>, args: &[u8]) {
    let mut sum: u8 = 0;
    let mut count = 0usize;
    for tok in args.split(|&c| c == b' ') {
        if tok.len() != 2 {
            return put(tx, b"ERR\r\n");
        }
        let (Some(hi), Some(lo)) = (hex_val(tok[0]), hex_val(tok[1])) else {
            return put(tx, b"ERR\r\n");
        };
        sum = sum.wrapping_add((hi << 4) | lo);
        count += 1;
        if count > SUM_MAX {
            return put(tx, b"ERR\r\n");
        }
    }
    if count == 0 {
        return put(tx, b"ERR\r\n");
    }
    put(
        tx,
        &[hex_upper(sum >> 4), hex_upper(sum & 0x0F), b'\r', b'\n'],
    );
}

fn handle_line(tx: &mut Tx<pac::USART2>, line: &[u8]) {
    if line == b"HELLO" {
        put(tx, b"HI\r\n");
    } else if let Some(args) = line.strip_prefix(b"MUL ") {
        cmd_mul(tx, args);
    } else if let Some(args) = line.strip_prefix(b"SUM ") {
        cmd_sum(tx, args);
    } else {
        put(tx, b"ERR\r\n");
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

    // Receive bytes via interrupt into RX_RING.
    rx.listen();
    cs::free(|cs| {
        let _ = RX_DEV.borrow(cs).replace(Some(rx));
    });
    // Safety: the handler above is the only code touching USART2's receive path.
    unsafe {
        cortex_m::peripheral::NVIC::unmask(pac::Interrupt::USART2);
    }

    put(&mut tx, b"ready\r\n");

    let mut line = [0u8; LINE_CAP];
    let mut len = 0usize;
    let mut too_long = false;

    loop {
        match next_byte() {
            b'\r' => {}
            b'\n' => {
                if too_long {
                    put(&mut tx, b"ERR\r\n");
                } else {
                    handle_line(&mut tx, &line[..len]);
                }
                len = 0;
                too_long = false;
            }
            b => {
                if len < LINE_CAP {
                    line[len] = b;
                    len += 1;
                } else {
                    too_long = true;
                }
            }
        }
    }
}
