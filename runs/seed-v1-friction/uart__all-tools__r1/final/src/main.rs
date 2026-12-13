//! Small command shell over USART2 (PA2/PA3) on the STM32F4 Discovery.
//!
//! Commands (each one line terminated by `\r\n`, answered by one line):
//!   PING              -> PONG
//!   ADD a b           -> decimal sum of two decimal numbers (each <= 1000000)
//!   CRC h1 h2 ...     -> CRC-16/MODBUS of 1..=32 hex bytes, 4 uppercase hex digits
//!   anything else     -> ERR
//!
//! Reception is interrupt driven and buffered in a ring buffer, so commands that
//! arrive back to back (or while a reply is being transmitted) are not lost.

#![no_main]
#![no_std]

use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac::{self, interrupt},
    prelude::*,
    rcc::Config,
    serial::Serial,
};

/// Size of the interrupt-fed receive ring buffer (power of two not required).
const RX_BUF_LEN: usize = 256;
/// Maximum length of one command line (excluding the terminating `\n`).
const MAX_LINE: usize = 160;
/// Maximum number of bytes accepted by `CRC`.
const MAX_CRC_BYTES: usize = 32;
/// Upper bound for `ADD` operands.
const ADD_MAX: u32 = 1_000_000;

/// Receive ring buffer. Written only by the USART2 interrupt (producer),
/// read only by the main loop (consumer).
static RX_BUF: [AtomicU8; RX_BUF_LEN] = [const { AtomicU8::new(0) }; RX_BUF_LEN];
/// Total number of bytes produced by the ISR (monotonic counter).
static RX_HEAD: AtomicUsize = AtomicUsize::new(0);
/// Total number of bytes consumed by the main loop (monotonic counter).
static RX_TAIL: AtomicUsize = AtomicUsize::new(0);

#[interrupt]
fn USART2() {
    // SAFETY: we only touch the USART2 status and data registers, which are
    // otherwise only used through the HAL objects created in `main`.
    let usart = unsafe { pac::Peripherals::steal() }.USART2;
    let sr = usart.sr().read();
    // Reading DR clears RXNE and (together with the SR read above) any ORE flag.
    let byte = usart.dr().read().dr().bits() as u8;
    if sr.rxne().bit_is_set() {
        let head = RX_HEAD.load(Ordering::Relaxed);
        let tail = RX_TAIL.load(Ordering::Acquire);
        if head.wrapping_sub(tail) < RX_BUF_LEN {
            RX_BUF[head % RX_BUF_LEN].store(byte, Ordering::Relaxed);
            RX_HEAD.store(head.wrapping_add(1), Ordering::Release);
        }
        // else: buffer full, byte dropped.
    }
}

/// Pop one received byte, if any (main-loop side of the ring buffer).
fn pop_rx() -> Option<u8> {
    let tail = RX_TAIL.load(Ordering::Relaxed);
    let head = RX_HEAD.load(Ordering::Acquire);
    if tail == head {
        return None;
    }
    let byte = RX_BUF[tail % RX_BUF_LEN].load(Ordering::Relaxed);
    RX_TAIL.store(tail.wrapping_add(1), Ordering::Release);
    Some(byte)
}

type UartTx = stm32f4xx_hal::serial::Tx<pac::USART2>;

fn send(tx: &mut UartTx, bytes: &[u8]) {
    for &b in bytes {
        let _ = nb::block!(tx.write(b));
    }
}

/// Send one reply line, i.e. the payload followed by `\r\n`.
fn send_line(tx: &mut UartTx, payload: &[u8]) {
    send(tx, payload);
    send(tx, b"\r\n");
}

/// Parse a decimal number made only of ASCII digits, value <= `ADD_MAX`.
fn parse_dec(s: &[u8]) -> Option<u32> {
    if s.is_empty() {
        return None;
    }
    let mut v: u32 = 0;
    for &c in s {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + u32::from(c - b'0');
        if v > ADD_MAX {
            return None;
        }
    }
    Some(v)
}

/// Value of one ASCII hex digit.
fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Write `n` in decimal (no leading zeros) followed by `\r\n`.
fn send_dec_line(tx: &mut UartTx, mut n: u32) {
    let mut buf = [0u8; 10];
    let mut i = buf.len();
    loop {
        i -= 1;
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        if n == 0 {
            break;
        }
    }
    send_line(tx, &buf[i..]);
}

/// CRC-16/MODBUS: poly 0x8005 (reflected 0xA001), init 0xFFFF, no final XOR.
fn crc16_modbus(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= u16::from(b);
        for _ in 0..8 {
            if crc & 1 != 0 {
                crc = (crc >> 1) ^ 0xA001;
            } else {
                crc >>= 1;
            }
        }
    }
    crc
}

/// Handle `ADD <a> <b>`; `args` is everything after `ADD `.
fn cmd_add(tx: &mut UartTx, args: &[u8]) {
    let mut parts = args.split(|&c| c == b' ');
    let a = parts.next().and_then(parse_dec);
    let b = parts.next().and_then(parse_dec);
    let extra = parts.next().is_some();
    match (a, b, extra) {
        (Some(a), Some(b), false) => send_dec_line(tx, a + b),
        _ => send_line(tx, b"ERR"),
    }
}

/// Handle `CRC <h1> ... <hn>`; `args` is everything after `CRC `.
fn cmd_crc(tx: &mut UartTx, args: &[u8]) {
    let mut data = [0u8; MAX_CRC_BYTES];
    let mut n = 0usize;
    for tok in args.split(|&c| c == b' ') {
        // Each token must be exactly two hex digits.
        if tok.len() != 2 || n == MAX_CRC_BYTES {
            send_line(tx, b"ERR");
            return;
        }
        match (hex_val(tok[0]), hex_val(tok[1])) {
            (Some(hi), Some(lo)) => {
                data[n] = (hi << 4) | lo;
                n += 1;
            }
            _ => {
                send_line(tx, b"ERR");
                return;
            }
        }
    }
    if n == 0 {
        send_line(tx, b"ERR");
        return;
    }
    let crc = crc16_modbus(&data[..n]);
    const HEX: &[u8; 16] = b"0123456789ABCDEF";
    let out = [
        HEX[((crc >> 12) & 0xF) as usize],
        HEX[((crc >> 8) & 0xF) as usize],
        HEX[((crc >> 4) & 0xF) as usize],
        HEX[(crc & 0xF) as usize],
    ];
    send_line(tx, &out);
}

/// Dispatch one complete command line (without its line terminator).
fn handle_line(tx: &mut UartTx, line: &[u8]) {
    if line == b"PING" {
        send_line(tx, b"PONG");
    } else if let Some(args) = line.strip_prefix(b"ADD ") {
        cmd_add(tx, args);
    } else if let Some(args) = line.strip_prefix(b"CRC ") {
        cmd_crc(tx, args);
    } else {
        send_line(tx, b"ERR");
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

    // Enable the RX-not-empty interrupt and route USART2 to the NVIC before
    // announcing readiness, so no incoming byte can be missed.
    // SAFETY: the USART2 interrupt handler is the only other user of the
    // receive path, and it synchronises with `main` via the atomics above.
    unsafe {
        pac::Peripherals::steal()
            .USART2
            .cr1()
            .modify(|_, w| w.rxneie().set_bit());
        cortex_m::peripheral::NVIC::unmask(pac::Interrupt::USART2);
    }

    send_line(&mut tx, b"ready");

    // Line assembly state.
    let mut line = [0u8; MAX_LINE];
    let mut len = 0usize;
    let mut overflow = false;

    loop {
        let Some(byte) = pop_rx() else {
            continue;
        };
        if byte == b'\n' {
            if overflow {
                send_line(&mut tx, b"ERR");
            } else {
                let mut content = &line[..len];
                if let Some((&b'\r', rest)) = content.split_last() {
                    content = rest;
                }
                handle_line(&mut tx, content);
            }
            len = 0;
            overflow = false;
        } else if len < MAX_LINE {
            line[len] = byte;
            len += 1;
        } else {
            overflow = true;
        }
    }
}
