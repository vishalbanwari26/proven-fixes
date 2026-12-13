//! Small command shell over USART2 (PA2/PA3) on the STM32F4 Discovery.
//!
//! Receive is interrupt driven: the USART2 ISR moves every received byte into
//! a ring buffer, so back-to-back commands are never lost while the main loop
//! is busy writing a reply.

#![no_main]
#![no_std]

use core::cell::RefCell;

use cortex_m::interrupt::Mutex;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    interrupt, nb, pac,
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
};

const LINE_MAX: usize = 128;

/// Byte ring buffer. Indices are u8 and wrap naturally; the buffer holds at
/// most 255 bytes at once.
struct Ring {
    buf: [u8; 256],
    head: u8, // next write position (ISR)
    tail: u8, // next read position (main)
}

impl Ring {
    const fn new() -> Self {
        Ring {
            buf: [0; 256],
            head: 0,
            tail: 0,
        }
    }

    fn push(&mut self, byte: u8) {
        if self.head.wrapping_sub(self.tail) == 255 {
            return; // full: drop the byte
        }
        self.buf[self.head as usize] = byte;
        self.head = self.head.wrapping_add(1);
    }

    fn pop(&mut self) -> Option<u8> {
        if self.head == self.tail {
            return None;
        }
        let byte = self.buf[self.tail as usize];
        self.tail = self.tail.wrapping_add(1);
        Some(byte)
    }
}

static RX: Mutex<RefCell<Ring>> = Mutex::new(RefCell::new(Ring::new()));

/// USART2 interrupt: drain every received byte into the ring buffer.
#[interrupt]
fn USART2() {
    let usart = unsafe { &*pac::USART2::ptr() };
    let sr = usart.sr().read();
    if sr.rxne().bit_is_set() {
        // Reading DR clears RXNE and any pending overrun/noise/framing flags.
        let byte = usart.dr().read().dr().bits() as u8;
        cortex_m::interrupt::free(|cs| RX.borrow(cs).borrow_mut().push(byte));
    } else if sr.ore().bit_is_set() || sr.pe().bit_is_set() || sr.fe().bit_is_set() || sr.nf().bit_is_set() {
        // Error without data: reading SR (done above) followed by DR clears it.
        let _ = usart.dr().read();
    }
}

fn pop_byte() -> Option<u8> {
    cortex_m::interrupt::free(|cs| RX.borrow(cs).borrow_mut().pop())
}

fn send(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    for &b in bytes {
        let _ = nb::block!(tx.write(b));
    }
}

/// Send a reply line (appends CRLF).
fn reply(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    send(tx, bytes);
    send(tx, b"\r\n");
}

/// Parse a decimal number in 0..=1000. Returns None on empty, non-digit or too large.
fn parse_dec_le_1000(tok: &[u8]) -> Option<u32> {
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

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Parse a two-digit hex byte.
fn parse_hex_byte(tok: &[u8]) -> Option<u8> {
    if tok.len() != 2 {
        return None;
    }
    Some(hex_val(tok[0])? << 4 | hex_val(tok[1])?)
}

const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

fn handle_line(tx: &mut Tx<pac::USART2>, line: &[u8]) {
    let mut tokens = line.split(|&c| c == b' ');
    let cmd = tokens.next().unwrap_or(&[]);

    match cmd {
        b"HELLO" => {
            if tokens.next().is_none() {
                reply(tx, b"HI");
            } else {
                reply(tx, b"ERR");
            }
        }
        b"MUL" => {
            let a = tokens.next().and_then(parse_dec_le_1000);
            let b = tokens.next().and_then(parse_dec_le_1000);
            let extra = tokens.next();
            match (a, b, extra) {
                (Some(a), Some(b), None) => {
                    let product = a * b; // at most 1000 * 1000
                    let mut digits = [0u8; 10];
                    let mut n = product;
                    let mut i = digits.len();
                    loop {
                        i -= 1;
                        digits[i] = b'0' + (n % 10) as u8;
                        n /= 10;
                        if n == 0 {
                            break;
                        }
                    }
                    reply(tx, &digits[i..]);
                }
                _ => reply(tx, b"ERR"),
            }
        }
        b"SUM" => {
            let mut sum: u8 = 0;
            let mut count: usize = 0;
            let mut ok = true;
            for tok in tokens {
                count += 1;
                match parse_hex_byte(tok) {
                    Some(v) if count <= 32 => sum = sum.wrapping_add(v),
                    _ => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && count >= 1 {
                let out = [
                    HEX_UPPER[(sum >> 4) as usize],
                    HEX_UPPER[(sum & 0x0F) as usize],
                ];
                reply(tx, &out);
            } else {
                reply(tx, b"ERR");
            }
        }
        _ => reply(tx, b"ERR"),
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

    // Enable RXNE interrupt and unmask USART2 in the NVIC.
    let usart = unsafe { &*pac::USART2::ptr() };
    usart.cr1().modify(|_, w| w.rxneie().set_bit());
    unsafe { cortex_m::peripheral::NVIC::unmask(pac::Interrupt::USART2) };

    reply(&mut tx, b"ready");

    let mut line = [0u8; LINE_MAX];
    let mut len: usize = 0;
    let mut overflow = false;

    loop {
        let Some(c) = pop_byte() else {
            continue;
        };

        if c == b'\n' {
            if overflow {
                reply(&mut tx, b"ERR");
            } else {
                // Strip the CR of the CRLF terminator.
                let mut end = len;
                if end > 0 && line[end - 1] == b'\r' {
                    end -= 1;
                }
                handle_line(&mut tx, &line[..end]);
            }
            len = 0;
            overflow = false;
        } else if len < LINE_MAX {
            line[len] = c;
            len += 1;
        } else {
            overflow = true;
        }
    }
}
