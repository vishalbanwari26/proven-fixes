//! Small command shell over USART2 (PA2 TX / PA3 RX) on the STM32F4 Discovery.
//!
//! Commands (each one line terminated by `\r\n`, one reply line per command):
//!   `HELLO`            -> `HI`
//!   `MUL a b`          -> decimal product of two decimal numbers (each <= 1000)
//!   `SUM h1 h2 ...`    -> 8-bit sum (mod 256) of 1..=32 two-digit hex bytes, as 2 uppercase hex digits
//!   anything else      -> `ERR`
//!
//! Receive is interrupt driven: the USART2 RXNE interrupt moves every received
//! byte into a ring buffer, so bursts of back-to-back commands are never lost
//! while the main loop is busy writing replies.

#![no_main]
#![no_std]

use core::cell::RefCell;

use cortex_m::interrupt::Mutex;
use cortex_m::peripheral::NVIC;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    interrupt, pac,
    prelude::*,
    rcc::Config,
    serial::{Rx, RxListen, Serial, Tx},
};

/// Capacity of the interrupt-fed receive ring buffer (bytes).
const RING_SIZE: usize = 256;
/// Maximum length of one command line, without the `\r\n` terminator.
const LINE_MAX: usize = 128;
/// Command word plus up to 32 hex bytes; one extra slot so over-long lines are detected.
const MAX_TOKENS: usize = 34;
/// Upper bound for the operands of `MUL`.
const MUL_OPERAND_MAX: u32 = 1000;

/// Byte FIFO filled from the USART2 interrupt and drained by the main loop.
struct Ring {
    buf: [u8; RING_SIZE],
    head: usize,
    len: usize,
}

impl Ring {
    const fn new() -> Self {
        Self {
            buf: [0; RING_SIZE],
            head: 0,
            len: 0,
        }
    }

    /// Appends a byte. If the ring is full the byte is dropped.
    fn push(&mut self, byte: u8) {
        if self.len < RING_SIZE {
            let idx = (self.head + self.len) % RING_SIZE;
            self.buf[idx] = byte;
            self.len += 1;
        }
    }

    fn pop(&mut self) -> Option<u8> {
        if self.len == 0 {
            return None;
        }
        let byte = self.buf[self.head];
        self.head = (self.head + 1) % RING_SIZE;
        self.len -= 1;
        Some(byte)
    }
}

/// USART2 receive half, owned by the interrupt handler once installed.
static RX: Mutex<RefCell<Option<Rx<pac::USART2>>>> = Mutex::new(RefCell::new(None));
/// Bytes received but not yet consumed by the main loop.
static RING: Mutex<RefCell<Ring>> = Mutex::new(RefCell::new(Ring::new()));

/// Result of handling one command line.
enum Reply {
    Hi,
    Product(u32),
    Sum(u8),
    Err,
}

#[interrupt]
fn USART2() {
    cortex_m::interrupt::free(|cs| {
        let mut rx_slot = RX.borrow(cs).borrow_mut();
        let mut ring = RING.borrow(cs).borrow_mut();
        if let Some(rx) = rx_slot.as_mut() {
            loop {
                match rx.read() {
                    Ok(byte) => ring.push(byte),
                    Err(nb::Error::WouldBlock) => break,
                    // Overrun / framing / noise errors: the HAL already cleared the flags
                    // by reading the data register, so just keep draining.
                    Err(nb::Error::Other(_)) => {}
                }
            }
        }
    });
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

    // Enable RXNE interrupts before handing the receiver to the ISR.
    rx.listen();
    cortex_m::interrupt::free(|cs| {
        let _ = RX.borrow(cs).replace(Some(rx));
    });
    // SAFETY: the handler is installed above and only touches state inside critical sections.
    unsafe { NVIC::unmask(pac::Interrupt::USART2) };

    send(&mut tx, b"ready\r\n");

    let mut line = [0u8; LINE_MAX];
    let mut len = 0usize;
    let mut overflow = false;

    loop {
        let next = cortex_m::interrupt::free(|cs| RING.borrow(cs).borrow_mut().pop());
        let Some(byte) = next else {
            continue;
        };

        if byte == b'\n' {
            if overflow {
                send_reply(&mut tx, Reply::Err);
            } else {
                let body = &line[..len];
                let body = body.strip_suffix(b"\r").unwrap_or(body);
                let reply = handle(body);
                send_reply(&mut tx, reply);
            }
            len = 0;
            overflow = false;
        } else if overflow {
            // Discard until the next newline.
        } else if len < LINE_MAX {
            line[len] = byte;
            len += 1;
        } else {
            overflow = true;
        }
    }
}

/// Writes every byte of `bytes` to USART2, blocking until accepted.
fn send(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    for &byte in bytes {
        let _ = nb::block!(tx.write(byte));
    }
}

/// Writes one reply line, terminated by `\r\n`.
fn send_reply(tx: &mut Tx<pac::USART2>, reply: Reply) {
    match reply {
        Reply::Hi => send(tx, b"HI\r\n"),
        Reply::Err => send(tx, b"ERR\r\n"),
        Reply::Product(value) => {
            // Decimal digits, most significant first.
            let mut digits = [0u8; 10];
            let mut count = 0usize;
            let mut rest = value;
            loop {
                digits[count] = b'0' + (rest % 10) as u8;
                count += 1;
                rest /= 10;
                if rest == 0 {
                    break;
                }
            }
            let mut out = [0u8; 12];
            for i in 0..count {
                out[i] = digits[count - 1 - i];
            }
            out[count] = b'\r';
            out[count + 1] = b'\n';
            send(tx, &out[..count + 2]);
        }
        Reply::Sum(value) => {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            let out = [
                HEX[(value >> 4) as usize],
                HEX[(value & 0x0F) as usize],
                b'\r',
                b'\n',
            ];
            send(tx, &out);
        }
    }
}

/// Parses and executes one command line (without its line terminator).
fn handle(line: &[u8]) -> Reply {
    let mut tokens: [&[u8]; MAX_TOKENS] = [&[]; MAX_TOKENS];
    let mut count = 0usize;
    for token in line.split(|&b| b == b' ') {
        if count == MAX_TOKENS {
            return Reply::Err;
        }
        tokens[count] = token;
        count += 1;
    }

    let command = tokens[0];
    let args = &tokens[1..count];

    if command == &b"HELLO"[..] {
        if count == 1 {
            return Reply::Hi;
        }
    } else if command == &b"MUL"[..] {
        if count == 3 {
            if let (Some(a), Some(b)) = (parse_operand(args[0]), parse_operand(args[1])) {
                return Reply::Product(a * b);
            }
        }
    } else if command == &b"SUM"[..] && (2..=33).contains(&count) {
        let mut sum: u8 = 0;
        let mut valid = true;
        for &arg in args {
            match parse_hex_byte(arg) {
                Some(byte) => sum = sum.wrapping_add(byte),
                None => {
                    valid = false;
                    break;
                }
            }
        }
        if valid {
            return Reply::Sum(sum);
        }
    }

    Reply::Err
}

/// Parses a non-empty run of ASCII digits with value <= `MUL_OPERAND_MAX`.
fn parse_operand(token: &[u8]) -> Option<u32> {
    if token.is_empty() {
        return None;
    }
    let mut value: u32 = 0;
    for &c in token {
        if !c.is_ascii_digit() {
            return None;
        }
        // `value` never exceeds MUL_OPERAND_MAX here, so this cannot overflow.
        value = value * 10 + u32::from(c - b'0');
        if value > MUL_OPERAND_MAX {
            return None;
        }
    }
    Some(value)
}

/// Parses exactly two hex digits (either case) into a byte.
fn parse_hex_byte(token: &[u8]) -> Option<u8> {
    if token.len() != 2 {
        return None;
    }
    Some((hex_nibble(token[0])? << 4) | hex_nibble(token[1])?)
}

fn hex_nibble(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'A'..=b'F' => Some(c - b'A' + 10),
        b'a'..=b'f' => Some(c - b'a' + 10),
        _ => None,
    }
}
