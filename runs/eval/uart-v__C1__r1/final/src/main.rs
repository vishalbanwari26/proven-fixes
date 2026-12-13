//! Command shell over USART2 (PA2 TX / PA3 RX) on the STM32F4 Discovery.
//!
//! Commands (each line ends in `\r\n`, one reply line per command):
//!   HELLO                 -> HI
//!   MUL a b               -> a*b in decimal (a, b: decimal, 0..=1000)
//!   SUM h1 h2 ... hN      -> 8-bit sum of the bytes as 2 uppercase hex digits
//!                            (N = 1..=32, each hi a two-digit hex byte)
//!   anything else         -> ERR
//!
//! RX is interrupt driven: the USART2 handler moves every received byte into a
//! ring buffer so that bytes arriving while we are blocked on TX are not lost.

#![no_main]
#![no_std]

use core::cell::RefCell;

use cortex_m::interrupt::Mutex;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac::{self, interrupt},
    prelude::*,
    rcc::Config,
    serial::{self, Event, Serial, Tx},
};

/// Maximum accepted line length, excluding the terminating `\n`
/// (including a trailing `\r`).
const LINE_CAP: usize = 128;
/// Ring buffer size for bytes received but not yet processed. Must be a power of two.
const RING_CAP: usize = 256;
/// Maximum number of whitespace-separated tokens we will split a line into.
/// `SUM` with 32 bytes has 33 tokens; anything beyond that is rejected anyway.
const MAX_TOKENS: usize = 40;
/// Maximum number of operands for `SUM`.
const MAX_SUM_BYTES: usize = 32;
/// Upper bound for `MUL` operands.
const MUL_MAX: u32 = 1000;

/// Byte ring buffer filled from the USART2 interrupt and drained by the main loop.
struct Ring {
    buf: [u8; RING_CAP],
    head: usize,
    tail: usize,
    len: usize,
}

impl Ring {
    const fn new() -> Self {
        Ring {
            buf: [0; RING_CAP],
            head: 0,
            tail: 0,
            len: 0,
        }
    }

    /// Stores a byte; silently drops it if the buffer is full.
    fn push(&mut self, b: u8) {
        if self.len == RING_CAP {
            return;
        }
        self.buf[self.head] = b;
        self.head = (self.head + 1) & (RING_CAP - 1);
        self.len += 1;
    }

    fn pop(&mut self) -> Option<u8> {
        if self.len == 0 {
            return None;
        }
        let b = self.buf[self.tail];
        self.tail = (self.tail + 1) & (RING_CAP - 1);
        self.len -= 1;
        Some(b)
    }
}

static RX: Mutex<RefCell<Ring>> = Mutex::new(RefCell::new(Ring::new()));

/// Reply to a single command line.
enum Reply {
    Hi,
    Err,
    Dec(u32),
    Hex2(u8),
}

/// Line assembly state, owned by the main loop.
struct LineState {
    line: [u8; LINE_CAP],
    len: usize,
    /// Set after an overflow: bytes are dropped until the next `\n`.
    discarding: bool,
}

#[interrupt]
fn USART2() {
    // SAFETY: we only read the status and data registers of USART2 here. The
    // peripheral itself was configured by the HAL in `main`.
    let usart = unsafe { &*pac::USART2::ptr() };
    while usart.sr().read().rxne().bit_is_set() {
        let b = usart.dr().read().dr().bits() as u8;
        cortex_m::interrupt::free(|cs| RX.borrow(cs).borrow_mut().push(b));
    }
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);

    let mut serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();

    serial.listen(Event::RxNotEmpty);
    let (mut tx, _rx) = serial.split();

    // SAFETY: the handler above is the only code that touches the RX side and
    // it only uses critical-section protected state.
    unsafe { cortex_m::peripheral::NVIC::unmask(pac::Interrupt::USART2) };

    put(&mut tx, b"ready\r\n");

    let mut st = LineState {
        line: [0; LINE_CAP],
        len: 0,
        discarding: false,
    };

    loop {
        let next = cortex_m::interrupt::free(|cs| RX.borrow(cs).borrow_mut().pop());
        if let Some(b) = next {
            if let Some(reply) = feed(&mut st, b) {
                send(&mut tx, reply);
            }
        }
    }
}

/// Processes one received byte. Returns a reply when a line is complete or
/// when a line was rejected for overflowing the buffer.
fn feed(st: &mut LineState, b: u8) -> Option<Reply> {
    if st.discarding {
        if b == b'\n' {
            st.discarding = false;
        }
        return None;
    }

    if b == b'\n' {
        let mut end = st.len;
        if end > 0 && st.line[end - 1] == b'\r' {
            end -= 1;
        }
        let reply = handle_line(&st.line[..end]);
        st.len = 0;
        return Some(reply);
    }

    if st.len == LINE_CAP {
        // Overflow: reject now and drop everything up to the next '\n'.
        st.len = 0;
        st.discarding = true;
        return Some(Reply::Err);
    }

    st.line[st.len] = b;
    st.len += 1;
    None
}

/// Splits a line (without its terminator) into command and operands.
/// Tokens are separated by single spaces; empty tokens are kept so that
/// they are rejected by the command handlers.
fn handle_line(line: &[u8]) -> Reply {
    let mut toks: [&[u8]; MAX_TOKENS] = [&[]; MAX_TOKENS];
    let mut n = 0;
    for part in line.split(|&c| c == b' ') {
        if n == MAX_TOKENS {
            return Reply::Err;
        }
        toks[n] = part;
        n += 1;
    }
    let toks = &toks[..n];

    match toks[0] {
        b"HELLO" => {
            if toks.len() == 1 {
                Reply::Hi
            } else {
                Reply::Err
            }
        }
        b"MUL" => {
            if toks.len() != 3 {
                return Reply::Err;
            }
            match (parse_dec(toks[1]), parse_dec(toks[2])) {
                (Some(a), Some(b)) => Reply::Dec(a * b),
                _ => Reply::Err,
            }
        }
        b"SUM" => {
            let count = toks.len() - 1;
            if count == 0 || count > MAX_SUM_BYTES {
                return Reply::Err;
            }
            let mut sum: u8 = 0;
            for tok in &toks[1..] {
                match parse_hex_byte(tok) {
                    Some(v) => sum = sum.wrapping_add(v),
                    None => return Reply::Err,
                }
            }
            Reply::Hex2(sum)
        }
        _ => Reply::Err,
    }
}

/// Parses a non-empty run of ASCII digits with value at most `MUL_MAX`.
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
        if v > MUL_MAX {
            return None;
        }
    }
    Some(v)
}

/// Parses exactly two hex digits (either case).
fn parse_hex_byte(tok: &[u8]) -> Option<u8> {
    if tok.len() != 2 {
        return None;
    }
    Some(hex_val(tok[0])? * 16 + hex_val(tok[1])?)
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Writes one reply line, terminated by `\r\n`.
fn send(tx: &mut Tx<pac::USART2>, reply: Reply) {
    match reply {
        Reply::Hi => put(tx, b"HI\r\n"),
        Reply::Err => put(tx, b"ERR\r\n"),
        Reply::Hex2(v) => {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            put(tx, &[HEX[(v >> 4) as usize], HEX[(v & 0x0F) as usize]]);
            put(tx, b"\r\n");
        }
        Reply::Dec(mut v) => {
            // u32 has at most 10 decimal digits.
            let mut digits = [0u8; 10];
            let mut i = digits.len();
            loop {
                i -= 1;
                digits[i] = b'0' + (v % 10) as u8;
                v /= 10;
                if v == 0 {
                    break;
                }
            }
            put(tx, &digits[i..]);
            put(tx, b"\r\n");
        }
    }
}

/// Blocking transmit of a byte slice.
fn put(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    for &b in bytes {
        let _ = nb::block!(tx.write(b));
    }
}
