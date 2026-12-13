//! Small command shell over USART2 (PA2/PA3, 115200 8N1) on the STM32F4 Discovery.
//!
//! Receive is interrupt driven: the USART2 RXNE interrupt copies every received
//! byte into a ring buffer, so bursts of back-to-back commands are never lost
//! while the main loop is busy writing a response. The main loop assembles
//! lines from the ring buffer and answers each one.
//!
//! Commands (each line ends with `\r\n`, answered with one line):
//!   HELLO            -> HI
//!   MUL a b          -> a*b in decimal (a, b: decimal, 0..=1000)
//!   SUM h1 .. hn     -> sum of the bytes (mod 256) as 2 uppercase hex digits
//!                       (n: 1..=32 two-digit hex bytes)
//!   anything else    -> ERR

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
    serial::{self, RxListen, Tx},
};

/// Size of the receive ring buffer (power of two not required).
const RING_SIZE: usize = 1024;
/// Maximum accepted line length (without the line terminator).
const LINE_MAX: usize = 160;
/// Maximum number of space-separated tokens we will split a line into.
const TOKEN_MAX: usize = 40;
/// Maximum number of data bytes in a SUM command.
const SUM_MAX: usize = 32;

/// Receive ring buffer, written only by the USART2 interrupt.
static RING: [AtomicU8; RING_SIZE] = [const { AtomicU8::new(0) }; RING_SIZE];
/// Total number of bytes ever stored (written only by the interrupt).
static HEAD: AtomicUsize = AtomicUsize::new(0);
/// Total number of bytes ever consumed (written only by the main loop).
static TAIL: AtomicUsize = AtomicUsize::new(0);

/// USART2 receive interrupt: move the received byte into the ring buffer.
#[interrupt]
fn USART2() {
    // SAFETY: we only touch USART2 registers, and only the receive data path
    // (SR read, DR read). The main thread never accesses USART2 registers
    // directly, it only uses the HAL `Tx` handle for writing.
    let usart = unsafe { &*pac::USART2::ptr() };
    // Read SR first, then DR: reading DR also clears any PE/FE/NF/ORE error flags.
    let sr = usart.sr().read();
    let data = usart.dr().read().dr().bits() as u8;
    if sr.rxne().bit_is_set() {
        let head = HEAD.load(Ordering::Relaxed);
        let tail = TAIL.load(Ordering::Acquire);
        // Drop the byte if the ring is full rather than overwrite unread data.
        if head.wrapping_sub(tail) < RING_SIZE {
            RING[head % RING_SIZE].store(data, Ordering::Relaxed);
            HEAD.store(head.wrapping_add(1), Ordering::Release);
        }
    }
}

/// Take one received byte from the ring buffer, if any.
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

fn write_bytes(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    for &b in bytes {
        let _ = nb::block!(tx.write(b));
    }
}

fn write_line(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    write_bytes(tx, bytes);
    write_bytes(tx, b"\r\n");
}

fn write_dec(tx: &mut Tx<pac::USART2>, mut value: u32) {
    let mut buf = [0u8; 10];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    write_bytes(tx, &buf[i..]);
}

/// Parse a decimal number of 1 to 4 digits with value at most 1000.
fn parse_dec_max_1000(token: &[u8]) -> Option<u32> {
    if token.is_empty() || token.len() > 4 {
        return None;
    }
    let mut value: u32 = 0;
    for &c in token {
        if !c.is_ascii_digit() {
            return None;
        }
        value = value * 10 + (c - b'0') as u32;
    }
    if value <= 1000 { Some(value) } else { None }
}

/// Parse exactly two hex digits (either case).
fn parse_hex_byte(token: &[u8]) -> Option<u8> {
    if token.len() != 2 {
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
    Some(nibble(token[0])? << 4 | nibble(token[1])?)
}

/// Answer one command line (without its `\r\n`).
fn handle_line(tx: &mut Tx<pac::USART2>, line: &[u8]) {
    // Split on single spaces. Empty tokens are kept, so stray or doubled
    // spaces make the line invalid rather than being silently skipped.
    let mut starts = [0usize; TOKEN_MAX];
    let mut ends = [0usize; TOKEN_MAX];
    let mut count = 0usize;
    let mut start = 0usize;
    let mut too_many = false;
    for (i, &c) in line.iter().enumerate() {
        if c == b' ' {
            if count == TOKEN_MAX {
                too_many = true;
                break;
            }
            starts[count] = start;
            ends[count] = i;
            count += 1;
            start = i + 1;
        }
    }
    if !too_many {
        if count == TOKEN_MAX {
            too_many = true;
        } else {
            starts[count] = start;
            ends[count] = line.len();
            count += 1;
        }
    }
    if too_many {
        write_line(tx, b"ERR");
        return;
    }

    let token = |k: usize| -> &[u8] { &line[starts[k]..ends[k]] };
    let name = token(0);

    if name == b"HELLO" && count == 1 {
        write_line(tx, b"HI");
    } else if name == b"MUL" && count == 3 {
        match (parse_dec_max_1000(token(1)), parse_dec_max_1000(token(2))) {
            (Some(a), Some(b)) => {
                write_dec(tx, a * b);
                write_bytes(tx, b"\r\n");
            }
            _ => write_line(tx, b"ERR"),
        }
    } else if name == b"SUM" && count >= 2 && count - 1 <= SUM_MAX {
        let mut sum: u8 = 0;
        let mut valid = true;
        for k in 1..count {
            match parse_hex_byte(token(k)) {
                Some(v) => sum = sum.wrapping_add(v),
                None => {
                    valid = false;
                    break;
                }
            }
        }
        if valid {
            let hex = b"0123456789ABCDEF";
            let out = [hex[(sum >> 4) as usize], hex[(sum & 0x0F) as usize]];
            write_line(tx, &out);
        } else {
            write_line(tx, b"ERR");
        }
    } else {
        write_line(tx, b"ERR");
    }
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);

    let serial = serial::Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();

    let (mut tx, mut rx) = serial.split();

    // Start receiving before announcing readiness so nothing sent right
    // after `ready` is lost.
    rx.listen();
    // SAFETY: the USART2 handler above is the only code that accesses the
    // receive side, and it is designed to run at any time.
    unsafe { NVIC::unmask(pac::Interrupt::USART2) };

    write_line(&mut tx, b"ready");

    let mut line = [0u8; LINE_MAX];
    let mut len = 0usize;
    let mut overflow = false;

    loop {
        match pop() {
            None => {}
            Some(b'\n') => {
                if overflow {
                    write_line(&mut tx, b"ERR");
                } else {
                    let content = match line[..len].last() {
                        Some(b'\r') => &line[..len - 1],
                        _ => &line[..len],
                    };
                    handle_line(&mut tx, content);
                }
                len = 0;
                overflow = false;
            }
            Some(b) => {
                if len < LINE_MAX {
                    line[len] = b;
                    len += 1;
                } else {
                    overflow = true;
                }
            }
        }
    }
}
