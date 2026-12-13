//! Small command shell over USART2 (PA2/PA3) at 115200 baud on the STM32F4 Discovery.
//!
//! Commands (each one line terminated by `\r\n`, answered with one line):
//!   PING             -> PONG
//!   ADD a b          -> a + b (decimal, a and b are 0..=1000000)
//!   CRC h1 .. hn     -> CRC-16/MODBUS of the bytes (1..=32 two-digit hex bytes), 4 uppercase hex digits
//!   anything else    -> ERR
//!
//! Reception is interrupt driven: the USART2 RXNE interrupt pushes every received byte into a
//! ring buffer, so bytes that arrive while a response is being transmitted are not lost.

#![no_main]
#![no_std]

use core::cell::UnsafeCell;
use core::sync::atomic::{AtomicUsize, Ordering};

use cortex_m::peripheral::NVIC;
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{pac, pac::interrupt, prelude::*, rcc::Config, serial::Serial};

const RX_BUF_SIZE: usize = 256;
const LINE_MAX: usize = 128;
const CRC_MAX_BYTES: usize = 32;
const ADD_MAX: u32 = 1_000_000;

/// Single-producer (USART2 ISR) / single-consumer (main loop) byte ring buffer.
struct RxRing {
    buf: UnsafeCell<[u8; RX_BUF_SIZE]>,
    head: AtomicUsize, // next write index, owned by the ISR
    tail: AtomicUsize, // next read index, owned by main
}

// SAFETY: the ISR is the only writer of `head` and of the slot at `head`; the main loop is the
// only writer of `tail`. Slots are published with a Release store on `head` and consumed after an
// Acquire load, so no slot is read and written concurrently.
unsafe impl Sync for RxRing {}

static RX: RxRing = RxRing {
    buf: UnsafeCell::new([0; RX_BUF_SIZE]),
    head: AtomicUsize::new(0),
    tail: AtomicUsize::new(0),
};

impl RxRing {
    /// Called from the ISR only. Drops the byte if the ring is full.
    fn push(&self, byte: u8) {
        let head = self.head.load(Ordering::Relaxed);
        let next = (head + 1) % RX_BUF_SIZE;
        if next == self.tail.load(Ordering::Acquire) {
            return; // full
        }
        // SAFETY: slot `head` is not visible to the consumer until `head` is stored below.
        unsafe { (*self.buf.get())[head] = byte };
        self.head.store(next, Ordering::Release);
    }

    /// Called from the main loop only.
    fn pop(&self) -> Option<u8> {
        let tail = self.tail.load(Ordering::Relaxed);
        if tail == self.head.load(Ordering::Acquire) {
            return None;
        }
        // SAFETY: slot `tail` was published by the ISR and is not written again until `tail` advances.
        let byte = unsafe { (*self.buf.get())[tail] };
        self.tail.store((tail + 1) % RX_BUF_SIZE, Ordering::Release);
        Some(byte)
    }
}

#[interrupt]
fn USART2() {
    // SAFETY: only this ISR touches the USART2 data register for reception.
    let usart2 = unsafe { &*pac::USART2::ptr() };
    if usart2.sr().read().rxne().bit_is_set() {
        let byte = usart2.dr().read().dr().bits() as u8;
        RX.push(byte);
    }
}

/// Blocking transmit of a byte slice.
fn send(tx: &mut stm32f4xx_hal::serial::Tx<pac::USART2>, data: &[u8]) {
    for &b in data {
        let _ = nb::block!(tx.write(b));
    }
}

/// Parse a decimal token (1+ ASCII digits). Returns None on empty input, non-digits or overflow.
fn parse_dec(tok: &[u8]) -> Option<u32> {
    if tok.is_empty() {
        return None;
    }
    let mut v: u32 = 0;
    for &c in tok {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v.checked_mul(10)?.checked_add((c - b'0') as u32)?;
    }
    Some(v)
}

/// Parse a two-digit hex token.
fn parse_hex_byte(tok: &[u8]) -> Option<u8> {
    if tok.len() != 2 {
        return None;
    }
    let hi = hex_val(tok[0])?;
    let lo = hex_val(tok[1])?;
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

/// CRC-16/MODBUS: reflected poly 0xA001, init 0xFFFF, no final xor.
fn crc16_modbus(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= b as u16;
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

const UPPER_HEX: &[u8; 16] = b"0123456789ABCDEF";

/// Write `value` in decimal into `out`, returning the number of bytes written.
fn fmt_dec(mut value: u32, out: &mut [u8; 12]) -> usize {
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

/// Handle one complete command line (without its line terminator) and write the response.
fn handle_line(tx: &mut stm32f4xx_hal::serial::Tx<pac::USART2>, line: &[u8]) {
    // Split on single spaces; empty tokens (double spaces, leading/trailing spaces) are invalid.
    let mut toks: [&[u8]; CRC_MAX_BYTES + 1] = [&[]; CRC_MAX_BYTES + 1];
    let mut count = 0usize;
    let mut start = 0usize;
    let mut too_many = false;
    for i in 0..=line.len() {
        if i == line.len() || line[i] == b' ' {
            if count == toks.len() {
                too_many = true;
                break;
            }
            toks[count] = &line[start..i];
            count += 1;
            start = i + 1;
        }
    }
    if too_many || count == 0 {
        send(tx, b"ERR\r\n");
        return;
    }
    let cmd = toks[0];
    let args = &toks[1..count];

    if cmd == b"PING" && args.is_empty() {
        send(tx, b"PONG\r\n");
    } else if cmd == b"ADD" && args.len() == 2 {
        match (parse_dec(args[0]), parse_dec(args[1])) {
            (Some(a), Some(b)) if a <= ADD_MAX && b <= ADD_MAX => {
                let mut out = [0u8; 12];
                let n = fmt_dec(a + b, &mut out);
                send(tx, &out[..n]);
                send(tx, b"\r\n");
            }
            _ => send(tx, b"ERR\r\n"),
        }
    } else if cmd == b"CRC" && !args.is_empty() && args.len() <= CRC_MAX_BYTES {
        let mut bytes = [0u8; CRC_MAX_BYTES];
        let mut ok = true;
        for (i, t) in args.iter().enumerate() {
            match parse_hex_byte(t) {
                Some(v) => bytes[i] = v,
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            let crc = crc16_modbus(&bytes[..args.len()]);
            let mut out = [0u8; 4];
            for (i, o) in out.iter_mut().enumerate() {
                let shift = 12 - 4 * i as u16;
                *o = UPPER_HEX[((crc >> shift) & 0xF) as usize];
            }
            send(tx, &out);
            send(tx, b"\r\n");
        } else {
            send(tx, b"ERR\r\n");
        }
    } else {
        send(tx, b"ERR\r\n");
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

    // Enable the RXNE interrupt on USART2 and unmask it in the NVIC.
    // SAFETY: USART2 is fully configured by the HAL above; only the RXNE enable bit is set here.
    unsafe {
        (*pac::USART2::ptr()).cr1().modify(|_, w| w.rxneie().set_bit());
        NVIC::unmask(pac::Interrupt::USART2);
    }

    send(&mut tx, b"ready\r\n");

    let mut line = [0u8; LINE_MAX];
    let mut len = 0usize;
    let mut overflow = false;

    loop {
        let Some(byte) = RX.pop() else {
            continue;
        };

        if byte == b'\n' {
            if overflow {
                send(&mut tx, b"ERR\r\n");
            } else {
                let mut end = len;
                if end > 0 && line[end - 1] == b'\r' {
                    end -= 1;
                }
                handle_line(&mut tx, &line[..end]);
            }
            len = 0;
            overflow = false;
        } else if !overflow {
            if len < LINE_MAX {
                line[len] = byte;
                len += 1;
            } else {
                overflow = true;
            }
        }
    }
}
