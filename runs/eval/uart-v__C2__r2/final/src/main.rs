//! Small command shell over USART2 (PA2/PA3, 115200 baud) on the STM32F4 Discovery.
//!
//! Received bytes are collected by the USART2 RXNE interrupt into a ring buffer,
//! so bytes sent back to back (in one burst) are never lost while a reply is being
//! written. The main loop assembles lines and answers them.

#![no_main]
#![no_std]

use core::cell::RefCell;

use cortex_m::interrupt::{Mutex, free as critical_section_run};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac,
    pac::interrupt,
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
};

const RING_SIZE: usize = 256;
const LINE_MAX: usize = 128;

struct Ring {
    buf: [u8; RING_SIZE],
    head: usize,
    tail: usize,
}

impl Ring {
    const fn new() -> Self {
        Ring {
            buf: [0; RING_SIZE],
            head: 0,
            tail: 0,
        }
    }

    fn push(&mut self, byte: u8) {
        let next = (self.head + 1) % RING_SIZE;
        if next != self.tail {
            self.buf[self.head] = byte;
            self.head = next;
        }
        // If full, the byte is dropped.
    }

    fn pop(&mut self) -> Option<u8> {
        if self.tail == self.head {
            None
        } else {
            let b = self.buf[self.tail];
            self.tail = (self.tail + 1) % RING_SIZE;
            Some(b)
        }
    }
}

static RX: Mutex<RefCell<Ring>> = Mutex::new(RefCell::new(Ring::new()));

/// USART2 receive-not-empty interrupt: move every received byte into the ring buffer.
#[interrupt]
fn USART2() {
    let usart = unsafe { &*pac::USART2::ptr() };
    loop {
        // Reading SR before DR clears any ORE/FE/NF/PE error flags.
        let sr = usart.sr().read();
        if sr.rxne().bit_is_clear() {
            break;
        }
        let byte = usart.dr().read().dr().bits() as u8;
        critical_section_run(|cs| RX.borrow(cs).borrow_mut().push(byte));
    }
}

fn pop_byte() -> Option<u8> {
    critical_section_run(|cs| RX.borrow(cs).borrow_mut().pop())
}

type UartTx = Tx<pac::USART2>;

fn write_all(tx: &mut UartTx, bytes: &[u8]) {
    for &b in bytes {
        let _ = nb::block!(tx.write(b));
    }
}

/// Write one reply line: the given bytes followed by CR LF.
fn reply(tx: &mut UartTx, bytes: &[u8]) {
    write_all(tx, bytes);
    write_all(tx, b"\r\n");
}

/// Parse a decimal number of 1 to 4 digits with value at most 1000.
fn parse_operand(tok: &[u8]) -> Option<u32> {
    if tok.is_empty() || tok.len() > 4 {
        return None;
    }
    let mut value: u32 = 0;
    for &c in tok {
        if !c.is_ascii_digit() {
            return None;
        }
        value = value * 10 + (c - b'0') as u32;
    }
    if value <= 1000 { Some(value) } else { None }
}

/// Value of one two-digit hex byte, accepting either letter case.
fn parse_hex_byte(tok: &[u8]) -> Option<u8> {
    if tok.len() != 2 {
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
    Some(nibble(tok[0])? * 16 + nibble(tok[1])?)
}

/// Write `value` in decimal into `buf`, returning the used tail of the buffer.
fn format_decimal(mut value: u32, buf: &mut [u8; 10]) -> &[u8] {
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

/// Handle one complete command line (without its line terminator).
fn handle_line(tx: &mut UartTx, line: &[u8]) {
    // Tokens are separated by single spaces; an empty token makes the line invalid.
    let mut tokens = line.split(|&c| c == b' ');
    let cmd = match tokens.next() {
        Some(c) => c,
        None => return reply(tx, b"ERR"),
    };

    match cmd {
        b"HELLO" => {
            if tokens.next().is_some() {
                return reply(tx, b"ERR");
            }
            reply(tx, b"HI");
        }
        b"MUL" => {
            let a = tokens.next().and_then(parse_operand);
            let b = tokens.next().and_then(parse_operand);
            if a.is_none() || b.is_none() || tokens.next().is_some() {
                return reply(tx, b"ERR");
            }
            let product = a.unwrap() * b.unwrap();
            let mut digits = [0u8; 10];
            let text = format_decimal(product, &mut digits);
            reply(tx, text);
        }
        b"SUM" => {
            let mut sum: u8 = 0;
            let mut count: usize = 0;
            for tok in tokens {
                match parse_hex_byte(tok) {
                    Some(v) => {
                        sum = sum.wrapping_add(v);
                        count += 1;
                    }
                    None => return reply(tx, b"ERR"),
                }
            }
            if count == 0 || count > 32 {
                return reply(tx, b"ERR");
            }
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            let out = [HEX[(sum >> 4) as usize], HEX[(sum & 0x0F) as usize]];
            reply(tx, &out);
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

    // Enable the RXNE interrupt in USART2 and in the NVIC, then allow interrupts.
    let usart = unsafe { &*pac::USART2::ptr() };
    usart.cr1().modify(|_, w| w.rxneie().set_bit());
    unsafe {
        cortex_m::peripheral::NVIC::unmask(pac::Interrupt::USART2);
        cortex_m::interrupt::enable();
    }

    reply(&mut tx, b"ready");

    let mut line = [0u8; LINE_MAX];
    let mut len: usize = 0;
    let mut overflow = false;

    loop {
        let byte = match pop_byte() {
            Some(b) => b,
            None => continue,
        };
        match byte {
            b'\r' => {}
            b'\n' => {
                if overflow {
                    reply(&mut tx, b"ERR");
                } else {
                    handle_line(&mut tx, &line[..len]);
                }
                len = 0;
                overflow = false;
            }
            _ => {
                if len < LINE_MAX {
                    line[len] = byte;
                    len += 1;
                } else {
                    overflow = true;
                }
            }
        }
    }
}
