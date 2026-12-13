//! Small command shell over USART2 (PA2/PA3, 115200 baud) on the STM32F4 Discovery.
//!
//! Receive is interrupt driven (RXNE) into a 256-byte ring buffer so that
//! back-to-back commands in one burst are never lost. The main loop assembles
//! lines terminated by `\n` (a preceding `\r` is stripped) and answers them.

#![no_main]
#![no_std]

use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{interrupt, pac, prelude::*, rcc::Config, serial::Serial};

const RX_SIZE: usize = 256; // must be a power of two
const LINE_MAX: usize = 160; // longest valid command ("SUM" + 32 bytes) is 99 chars

static RX_BUF: [AtomicU8; RX_SIZE] = [const { AtomicU8::new(0) }; RX_SIZE];
static RX_HEAD: AtomicUsize = AtomicUsize::new(0); // written by ISR only
static RX_TAIL: AtomicUsize = AtomicUsize::new(0); // written by main only

/// RXNE interrupt: move each received byte into the ring buffer.
#[interrupt]
fn USART2() {
    // SAFETY: we only touch USART2's status and data registers, which the
    // main loop never accesses after setup.
    let usart = unsafe { &*pac::USART2::ptr() };
    let sr = usart.sr().read();
    if sr.rxne().bit_is_set() || sr.ore().bit_is_set() {
        // Reading DR clears RXNE, and reading SR then DR clears ORE.
        let byte = usart.dr().read().dr().bits() as u8;
        if sr.rxne().bit_is_set() {
            let head = RX_HEAD.load(Ordering::Relaxed);
            let tail = RX_TAIL.load(Ordering::Acquire);
            if head.wrapping_sub(tail) < RX_SIZE {
                RX_BUF[head % RX_SIZE].store(byte, Ordering::Relaxed);
                RX_HEAD.store(head.wrapping_add(1), Ordering::Release);
            }
            // else: buffer full, byte dropped
        }
    }
}

/// Pop one byte from the ring buffer, if any (main loop only).
fn pop_byte() -> Option<u8> {
    let tail = RX_TAIL.load(Ordering::Relaxed);
    let head = RX_HEAD.load(Ordering::Acquire);
    if tail == head {
        return None;
    }
    let byte = RX_BUF[tail % RX_SIZE].load(Ordering::Relaxed);
    RX_TAIL.store(tail.wrapping_add(1), Ordering::Release);
    Some(byte)
}

type Tx = stm32f4xx_hal::serial::Tx<pac::USART2>;

fn send(tx: &mut Tx, bytes: &[u8]) {
    for &b in bytes {
        let _ = nb::block!(tx.write(b));
    }
}

/// Send `body` followed by CRLF.
fn send_line(tx: &mut Tx, body: &[u8]) {
    send(tx, body);
    send(tx, b"\r\n");
}

/// Parse a decimal number of at most 1000 (digits only, at least one).
fn parse_dec_max_1000(s: &[u8]) -> Option<u32> {
    if s.is_empty() {
        return None;
    }
    let mut v: u32 = 0;
    for &c in s {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + (c - b'0') as u32;
        if v > 1000 {
            return None;
        }
    }
    Some(v)
}

/// Parse a two-digit hex byte (either case).
fn parse_hex_byte(s: &[u8]) -> Option<u8> {
    if s.len() != 2 {
        return None;
    }
    let hi = hex_val(s[0])?;
    let lo = hex_val(s[1])?;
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

/// Write `v` as decimal digits into `out`, returning the used tail slice start.
fn fmt_dec(mut v: u32, out: &mut [u8; 10]) -> &[u8] {
    let mut i = out.len();
    loop {
        i -= 1;
        out[i] = b'0' + (v % 10) as u8;
        v /= 10;
        if v == 0 {
            break;
        }
    }
    &out[i..]
}

/// Split a line on single spaces. Empty tokens (leading, trailing or doubled
/// spaces) are reported as an error by returning `None`.
fn split_tokens<'a>(line: &'a [u8], tokens: &mut [&'a [u8]; 33]) -> Option<usize> {
    let mut n = 0usize;
    let mut start = 0usize;
    for i in 0..=line.len() {
        if i == line.len() || line[i] == b' ' {
            let tok = &line[start..i];
            if tok.is_empty() {
                return None;
            }
            if n == tokens.len() {
                return None;
            }
            tokens[n] = tok;
            n += 1;
            start = i + 1;
        }
    }
    Some(n)
}

fn handle_line(tx: &mut Tx, line: &[u8]) {
    let mut tokens: [&[u8]; 33] = [&[]; 33];
    let n = match split_tokens(line, &mut tokens) {
        Some(n) => n,
        None => return send_line(tx, b"ERR"),
    };
    if n == 0 {
        return send_line(tx, b"ERR");
    }

    match tokens[0] {
        b"HELLO" if n == 1 => send_line(tx, b"HI"),

        b"MUL" if n == 3 => {
            match (parse_dec_max_1000(tokens[1]), parse_dec_max_1000(tokens[2])) {
                (Some(a), Some(b)) => {
                    let mut buf = [0u8; 10];
                    let digits = fmt_dec(a * b, &mut buf);
                    send_line(tx, digits);
                }
                _ => send_line(tx, b"ERR"),
            }
        }

        b"SUM" if n >= 2 && n - 1 <= 32 => {
            let mut sum: u8 = 0;
            let mut ok = true;
            for tok in &tokens[1..n] {
                match parse_hex_byte(tok) {
                    Some(v) => sum = sum.wrapping_add(v),
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok {
                const HEX: &[u8; 16] = b"0123456789ABCDEF";
                let out = [HEX[(sum >> 4) as usize], HEX[(sum & 0x0F) as usize]];
                send_line(tx, &out);
            } else {
                send_line(tx, b"ERR");
            }
        }

        _ => send_line(tx, b"ERR"),
    }
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));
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

    // Enable the RXNE interrupt and unmask USART2 in the NVIC before
    // announcing readiness, so no command bytes can be missed.
    // SAFETY: USART2 is fully configured by Serial::new; setting RXNEIE only
    // makes the ISR run. Unmasking the interrupt is required for it to fire.
    unsafe {
        let usart = &*pac::USART2::ptr();
        usart.cr1().modify(|_, w| w.rxneie().set_bit());
        cortex_m::peripheral::NVIC::unmask(pac::Interrupt::USART2);
    }

    send_line(&mut tx, b"ready");

    let mut line = [0u8; LINE_MAX];
    let mut len = 0usize;
    let mut overflow = false;

    loop {
        let byte = match pop_byte() {
            Some(b) => b,
            None => {
                cortex_m::asm::wfi();
                continue;
            }
        };

        if byte == b'\n' {
            // Strip a trailing CR.
            if len > 0 && line[len - 1] == b'\r' {
                len -= 1;
            }
            if overflow {
                send_line(&mut tx, b"ERR");
            } else {
                handle_line(&mut tx, &line[..len]);
            }
            len = 0;
            overflow = false;
        } else if len < LINE_MAX {
            line[len] = byte;
            len += 1;
        } else {
            overflow = true;
        }
    }
}
