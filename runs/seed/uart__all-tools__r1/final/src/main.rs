//! Small command shell over USART2 (PA2/PA3, 115200 8N1) on the STM32F4 Discovery.
//!
//! Commands (each one line terminated by `\r\n`, one reply line per command):
//!   PING              -> PONG
//!   ADD a b           -> decimal sum of two decimal numbers (0..=1000000)
//!   CRC h1 h2 ...     -> CRC-16/MODBUS of 1..=32 hex bytes, 4 uppercase hex digits
//!   anything else     -> ERR
//!
//! Reception is polled. Bytes received while a reply is being transmitted are
//! buffered in a ring buffer, so back-to-back commands in one burst are not lost.

#![no_main]
#![no_std]

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac,
    prelude::*,
    rcc::Config,
    serial::{Rx, Serial, Tx},
};

/// Maximum accepted line length (longest valid line is `CRC` + 32 two-digit bytes = 99 chars).
const LINE_MAX: usize = 128;
/// Size of the receive ring buffer (must be a power of two).
const RING_SIZE: usize = 256;
/// Maximum number of bytes in a CRC command.
const CRC_MAX_BYTES: usize = 32;
/// Largest operand accepted by ADD.
const ADD_OPERAND_MAX: u32 = 1_000_000;

/// USART2 transmitter/receiver plus a receive ring buffer that is filled
/// whenever the transmitter is waiting, so no received byte is dropped
/// while a reply is being sent.
struct Io {
    tx: Tx<pac::USART2>,
    rx: Rx<pac::USART2>,
    ring: [u8; RING_SIZE],
    head: usize,
    tail: usize,
}

impl Io {
    fn new(tx: Tx<pac::USART2>, rx: Rx<pac::USART2>) -> Self {
        Io {
            tx,
            rx,
            ring: [0; RING_SIZE],
            head: 0,
            tail: 0,
        }
    }

    /// Move every byte currently available from the UART into the ring buffer.
    fn pump(&mut self) {
        loop {
            match self.rx.read() {
                Ok(b) => {
                    let next = (self.head + 1) % RING_SIZE;
                    if next != self.tail {
                        self.ring[self.head] = b;
                        self.head = next;
                    }
                    // If the ring is full the byte is dropped; the main loop
                    // consumes far faster than the link delivers, so this is not expected.
                }
                Err(nb::Error::WouldBlock) => break,
                // Overrun/framing/noise: the HAL read clears the flags; keep going.
                Err(nb::Error::Other(_)) => continue,
            }
        }
    }

    /// Return the next received byte, if any.
    fn next_byte(&mut self) -> Option<u8> {
        self.pump();
        if self.tail == self.head {
            None
        } else {
            let b = self.ring[self.tail];
            self.tail = (self.tail + 1) % RING_SIZE;
            Some(b)
        }
    }

    /// Transmit one byte, buffering any received bytes while waiting.
    fn put_byte(&mut self, b: u8) {
        loop {
            self.pump();
            match self.tx.write(b) {
                Ok(()) => return,
                Err(nb::Error::WouldBlock) => {}
                Err(nb::Error::Other(_)) => return,
            }
        }
    }

    fn put_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.put_byte(b);
        }
    }

    /// Send a reply line terminated by `\r\n`.
    fn send_line(&mut self, bytes: &[u8]) {
        self.put_bytes(bytes);
        self.put_bytes(b"\r\n");
    }
}

/// Parse an unsigned decimal token (digits only), bounded by `ADD_OPERAND_MAX`.
fn parse_operand(tok: &[u8]) -> Option<u32> {
    if tok.is_empty() {
        return None;
    }
    let mut value: u32 = 0;
    for &c in tok {
        if !c.is_ascii_digit() {
            return None;
        }
        value = value.checked_mul(10)?.checked_add((c - b'0') as u32)?;
        if value > ADD_OPERAND_MAX {
            return None;
        }
    }
    Some(value)
}

/// Value of a single ASCII hex digit.
fn hex_val(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

/// Parse a two-digit hex token into a byte.
fn parse_hex_byte(tok: &[u8]) -> Option<u8> {
    if tok.len() != 2 {
        return None;
    }
    Some(hex_val(tok[0])? << 4 | hex_val(tok[1])?)
}

/// CRC-16/MODBUS: poly 0x8005 (reflected 0xA001), init 0xFFFF, no final xor.
fn crc16_modbus(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &byte in data {
        crc ^= byte as u16;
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

const HEX_UPPER: &[u8; 16] = b"0123456789ABCDEF";

/// Write `value` as decimal into `out`, returning the used tail slice start index.
fn format_decimal(mut value: u32, out: &mut [u8; 12]) -> usize {
    let mut i = out.len();
    loop {
        i -= 1;
        out[i] = b'0' + (value % 10) as u8;
        value /= 10;
        if value == 0 {
            break;
        }
    }
    i
}

/// Process one complete command line (without its terminator).
fn handle_line(io: &mut Io, line: &[u8], overflowed: bool) {
    if overflowed {
        io.send_line(b"ERR");
        return;
    }

    let mut parts = line.split(|&c| c == b' ');
    let cmd = parts.next().unwrap_or(&[]);

    match cmd {
        b"PING" => {
            if parts.next().is_none() {
                io.send_line(b"PONG");
            } else {
                io.send_line(b"ERR");
            }
        }
        b"ADD" => {
            let a = parts.next().and_then(parse_operand);
            let b = parts.next().and_then(parse_operand);
            let extra = parts.next();
            match (a, b, extra) {
                (Some(a), Some(b), None) => {
                    let sum = a + b; // at most 2_000_000, fits in u32
                    let mut buf = [0u8; 12];
                    let start = format_decimal(sum, &mut buf);
                    io.send_line(&buf[start..]);
                }
                _ => io.send_line(b"ERR"),
            }
        }
        b"CRC" => {
            let mut data = [0u8; CRC_MAX_BYTES];
            let mut count = 0usize;
            let mut ok = true;
            for tok in parts {
                if count == CRC_MAX_BYTES {
                    ok = false;
                    break;
                }
                match parse_hex_byte(tok) {
                    Some(v) => {
                        data[count] = v;
                        count += 1;
                    }
                    None => {
                        ok = false;
                        break;
                    }
                }
            }
            if ok && count >= 1 {
                let crc = crc16_modbus(&data[..count]);
                let out = [
                    HEX_UPPER[((crc >> 12) & 0xF) as usize],
                    HEX_UPPER[((crc >> 8) & 0xF) as usize],
                    HEX_UPPER[((crc >> 4) & 0xF) as usize],
                    HEX_UPPER[(crc & 0xF) as usize],
                ];
                io.send_line(&out);
            } else {
                io.send_line(b"ERR");
            }
        }
        _ => io.send_line(b"ERR"),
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

    let (tx, rx) = serial.split();
    let mut io = Io::new(tx, rx);

    io.send_line(b"ready");

    let mut line = [0u8; LINE_MAX];
    let mut len = 0usize;
    let mut overflowed = false;

    loop {
        let Some(b) = io.next_byte() else {
            continue;
        };
        match b {
            b'\r' => {
                handle_line(&mut io, &line[..len], overflowed);
                len = 0;
                overflowed = false;
            }
            b'\n' => {
                // Line terminator is "\r\n"; the '\n' is ignored.
            }
            _ => {
                if len < LINE_MAX {
                    line[len] = b;
                    len += 1;
                } else {
                    overflowed = true;
                }
            }
        }
    }
}
