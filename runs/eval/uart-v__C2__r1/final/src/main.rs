//! Small command shell over USART2 (PA2/PA3) on the STM32F4 Discovery.
//!
//! Received bytes are collected by the USART2 RXNE interrupt into a ring
//! buffer, so bursts of back-to-back commands are not lost while the main
//! loop is busy transmitting a reply. The main loop assembles lines and
//! answers them.

#![no_main]
#![no_std]

use core::cell::RefCell;

use cortex_m::interrupt::{self as ci, Mutex};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    interrupt, pac,
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
};

const RING_SIZE: usize = 512;
/// Maximum command length in bytes, excluding the line terminator.
const LINE_MAX: usize = 128;
/// Maximum number of arguments the SUM command accepts.
const SUM_MAX_ARGS: usize = 32;
/// Number of argument slots we keep; anything beyond is only counted.
const ARG_SLOTS: usize = SUM_MAX_ARGS + 1;

const HEX_DIGITS: &[u8; 16] = b"0123456789ABCDEF";

/// Single-producer (USART2 ISR) / single-consumer (main loop) byte ring.
struct Ring {
    buf: [u8; RING_SIZE],
    head: usize,
    tail: usize,
    len: usize,
}

impl Ring {
    const fn new() -> Self {
        Ring {
            buf: [0; RING_SIZE],
            head: 0,
            tail: 0,
            len: 0,
        }
    }

    fn push(&mut self, byte: u8) {
        if self.len == RING_SIZE {
            // Full: drop the byte. Cannot happen with the main loop draining
            // the ring between replies, but never block in an ISR.
            return;
        }
        self.buf[self.head] = byte;
        self.head = (self.head + 1) % RING_SIZE;
        self.len += 1;
    }

    fn pop(&mut self) -> Option<u8> {
        if self.len == 0 {
            return None;
        }
        let byte = self.buf[self.tail];
        self.tail = (self.tail + 1) % RING_SIZE;
        self.len -= 1;
        Some(byte)
    }
}

static RX: Mutex<RefCell<Ring>> = Mutex::new(RefCell::new(Ring::new()));

#[interrupt]
fn USART2() {
    let usart = unsafe { &*pac::USART2::ptr() };
    // Reading SR and then DR clears RXNE and any PE/FE/NF/ORE error flags.
    let sr = usart.sr().read();
    let byte = usart.dr().read().dr().bits() as u8;
    if sr.rxne().bit_is_set() {
        ci::free(|cs| RX.borrow(cs).borrow_mut().push(byte));
    }
}

fn put(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    for &b in bytes {
        let _ = nb::block!(tx.write(b));
    }
}

fn put_line(tx: &mut Tx<pac::USART2>, text: &[u8]) {
    put(tx, text);
    put(tx, b"\r\n");
}

/// Parse a decimal number of 1 to 4 digits with value at most 1000.
fn parse_dec(s: &[u8]) -> Option<u32> {
    if s.is_empty() || s.len() > 4 {
        return None;
    }
    let mut value: u32 = 0;
    for &c in s {
        if !c.is_ascii_digit() {
            return None;
        }
        value = value * 10 + (c - b'0') as u32;
    }
    if value > 1000 { None } else { Some(value) }
}

/// Parse exactly two hex digits (either case) into a byte.
fn parse_hex_byte(s: &[u8]) -> Option<u8> {
    if s.len() != 2 {
        return None;
    }
    let nibble = |c: u8| -> Option<u8> {
        match c {
            b'0'..=b'9' => Some(c - b'0'),
            b'a'..=b'f' => Some(c - b'a' + 10),
            b'A'..=b'F' => Some(c - b'A' + 10),
            _ => None,
        }
    };
    Some((nibble(s[0])? << 4) | nibble(s[1])?)
}

/// Write `value` in decimal, returning the used part of `buf`.
fn fmt_dec(mut value: u32, buf: &mut [u8; 10]) -> &[u8] {
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    &buf[i..]
}

fn respond(tx: &mut Tx<pac::USART2>, cmd: &[u8]) {
    let mut name: &[u8] = &[];
    let mut args: [&[u8]; ARG_SLOTS] = [&[]; ARG_SLOTS];
    let mut argc = 0usize;

    for (idx, token) in cmd.split(|&c| c == b' ').enumerate() {
        if idx == 0 {
            name = token;
        } else {
            if argc < ARG_SLOTS {
                args[argc] = token;
            }
            argc += 1;
        }
    }

    if name == b"HELLO" && argc == 0 {
        put_line(tx, b"HI");
    } else if name == b"MUL" && argc == 2 {
        match (parse_dec(args[0]), parse_dec(args[1])) {
            (Some(a), Some(b)) => {
                let mut buf = [0u8; 10];
                let digits = fmt_dec(a * b, &mut buf);
                put_line(tx, digits);
            }
            _ => put_line(tx, b"ERR"),
        }
    } else if name == b"SUM" && (1..=SUM_MAX_ARGS).contains(&argc) {
        let mut sum: u8 = 0;
        let mut ok = true;
        for arg in &args[..argc] {
            match parse_hex_byte(arg) {
                Some(v) => sum = sum.wrapping_add(v),
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            put_line(
                tx,
                &[
                    HEX_DIGITS[(sum >> 4) as usize],
                    HEX_DIGITS[(sum & 0x0F) as usize],
                ],
            );
        } else {
            put_line(tx, b"ERR");
        }
    } else {
        put_line(tx, b"ERR");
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

    // Enable the receive interrupt before announcing readiness so that no
    // byte sent after `ready` is missed.
    {
        let usart = unsafe { &*pac::USART2::ptr() };
        usart.cr1().modify(|_, w| w.rxneie().set_bit());
    }
    unsafe { cortex_m::peripheral::NVIC::unmask(pac::Interrupt::USART2) };

    put_line(&mut tx, b"ready");

    let mut line = [0u8; LINE_MAX];
    let mut len = 0usize;
    let mut overflow = false;

    loop {
        let next = ci::free(|cs| RX.borrow(cs).borrow_mut().pop());
        let Some(byte) = next else {
            continue;
        };

        if byte == b'\n' {
            if overflow {
                put_line(&mut tx, b"ERR");
            } else {
                let mut end = len;
                if end > 0 && line[end - 1] == b'\r' {
                    end -= 1;
                }
                respond(&mut tx, &line[..end]);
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
