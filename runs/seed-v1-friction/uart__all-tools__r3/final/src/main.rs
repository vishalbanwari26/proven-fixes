//! Small command shell over USART2 (PA2/PA3, 115200 8N1) on the STM32F4 Discovery.
//!
//! Received bytes are drained by the USART2 RX interrupt into a ring buffer, so
//! commands that arrive while a response is being transmitted are not lost.
//! The main loop assembles CR LF terminated lines and answers each one.

#![no_main]
#![no_std]

use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac::{self, interrupt},
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
};

/// Capacity of the RX ring buffer (must be a power of two).
const RX_CAP: usize = 256;
/// Longest accepted line (without the CR LF terminator).
const LINE_CAP: usize = 128;

const ZERO: AtomicU8 = AtomicU8::new(0);
/// Written only by the RX interrupt.
static RX_BUF: [AtomicU8; RX_CAP] = [ZERO; RX_CAP];
static RX_HEAD: AtomicUsize = AtomicUsize::new(0);
/// Written only by the main loop.
static RX_TAIL: AtomicUsize = AtomicUsize::new(0);

/// USART2 RX interrupt: move every received byte into the ring buffer.
#[interrupt]
fn USART2() {
    // SAFETY: we only touch the USART2 status and data registers, and the
    // main loop never accesses them after setup except through `Tx`.
    let usart = unsafe { &*pac::USART2::ptr() };
    let sr = usart.sr().read();
    if sr.rxne().bit_is_set() || sr.ore().bit_is_set() {
        // Reading DR (after SR) clears RXNE and ORE.
        let byte = usart.dr().read().dr().bits() as u8;
        if sr.rxne().bit_is_set() {
            let head = RX_HEAD.load(Ordering::Relaxed);
            let tail = RX_TAIL.load(Ordering::Acquire);
            if head.wrapping_sub(tail) < RX_CAP {
                RX_BUF[head % RX_CAP].store(byte, Ordering::Relaxed);
                RX_HEAD.store(head.wrapping_add(1), Ordering::Release);
            }
        }
    }
}

/// Take the next received byte, if any (main loop side of the ring buffer).
fn pop() -> Option<u8> {
    let tail = RX_TAIL.load(Ordering::Relaxed);
    let head = RX_HEAD.load(Ordering::Acquire);
    if tail == head {
        return None;
    }
    let byte = RX_BUF[tail % RX_CAP].load(Ordering::Relaxed);
    RX_TAIL.store(tail.wrapping_add(1), Ordering::Release);
    Some(byte)
}

fn send(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    for &b in bytes {
        let _ = nb::block!(tx.write(b));
    }
}

fn send_line(tx: &mut Tx<pac::USART2>, text: &[u8]) {
    send(tx, text);
    send(tx, b"\r\n");
}

/// CRC-16/MODBUS: poly 0xA001 (reflected), init 0xFFFF, no final XOR.
fn crc16_update(mut crc: u16, byte: u8) -> u16 {
    crc ^= byte as u16;
    for _ in 0..8 {
        if crc & 1 != 0 {
            crc = (crc >> 1) ^ 0xA001;
        } else {
            crc >>= 1;
        }
    }
    crc
}

fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Parse a decimal number of 1..=7 digits with value <= 1000000.
fn parse_operand(tok: &[u8]) -> Option<u32> {
    if tok.is_empty() || tok.len() > 7 {
        return None;
    }
    let mut value: u32 = 0;
    for &c in tok {
        if !c.is_ascii_digit() {
            return None;
        }
        value = value * 10 + (c - b'0') as u32;
    }
    if value <= 1_000_000 { Some(value) } else { None }
}

/// Write `value` as decimal into `out`, returning the number of bytes written.
fn format_decimal(mut value: u32, out: &mut [u8]) -> usize {
    let mut tmp = [0u8; 10];
    let mut n = 0;
    loop {
        tmp[n] = b'0' + (value % 10) as u8;
        n += 1;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    for i in 0..n {
        out[i] = tmp[n - 1 - i];
    }
    n
}

/// Execute one command line (without its terminator), writing the response
/// text into `out`. Returns the response length; it never includes CR LF.
fn handle(cmd: &[u8], out: &mut [u8; 16]) -> usize {
    if cmd == b"PING" {
        out[..4].copy_from_slice(b"PONG");
        return 4;
    }

    if let Some(rest) = cmd.strip_prefix(b"ADD ") {
        if let Some(sep) = rest.iter().position(|&c| c == b' ') {
            let (a_tok, b_tok) = (&rest[..sep], &rest[sep + 1..]);
            if let (Some(a), Some(b)) = (parse_operand(a_tok), parse_operand(b_tok)) {
                return format_decimal(a + b, out);
            }
        }
        out[..3].copy_from_slice(b"ERR");
        return 3;
    }

    if let Some(rest) = cmd.strip_prefix(b"CRC ") {
        let mut crc: u16 = 0xFFFF;
        let mut count = 0usize;
        let mut valid = true;
        for tok in rest.split(|&c| c == b' ') {
            let byte = match tok {
                [h, l] => match (hex_val(*h), hex_val(*l)) {
                    (Some(h), Some(l)) => (h << 4) | l,
                    _ => {
                        valid = false;
                        break;
                    }
                },
                _ => {
                    valid = false;
                    break;
                }
            };
            crc = crc16_update(crc, byte);
            count += 1;
        }
        if valid && (1..=32).contains(&count) {
            const HEX: &[u8; 16] = b"0123456789ABCDEF";
            for (i, shift) in [12u32, 8, 4, 0].into_iter().enumerate() {
                out[i] = HEX[((crc >> shift) & 0xF) as usize];
            }
            return 4;
        }
    }

    out[..3].copy_from_slice(b"ERR");
    3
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

    let (mut tx, _rx) = serial.split();

    // Enable the RX-not-empty interrupt and let the NVIC deliver it.
    // SAFETY: the RX interrupt handler is the only other user of USART2 and
    // it is installed before the interrupt is unmasked.
    unsafe {
        let usart = &*pac::USART2::ptr();
        usart.cr1().modify(|_, w| w.rxneie().set_bit());
        cortex_m::peripheral::NVIC::unmask(pac::Interrupt::USART2);
    }

    send_line(&mut tx, b"ready");

    let mut line = [0u8; LINE_CAP];
    let mut len = 0usize;
    let mut overflow = false;
    let mut resp = [0u8; 16];

    loop {
        let Some(byte) = pop() else {
            continue;
        };

        if byte == b'\n' {
            if overflow {
                send_line(&mut tx, b"ERR");
            } else {
                // Strip the CR that precedes the LF.
                let end = if len > 0 && line[len - 1] == b'\r' { len - 1 } else { len };
                let n = handle(&line[..end], &mut resp);
                send_line(&mut tx, &resp[..n]);
            }
            len = 0;
            overflow = false;
        } else if overflow {
            // Discard the rest of an over-long line.
        } else if len < LINE_CAP {
            line[len] = byte;
            len += 1;
        } else {
            overflow = true;
        }
    }
}
