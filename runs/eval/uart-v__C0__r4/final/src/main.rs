//! Small command shell over USART2 (PA2/PA3) on the STM32F4 Discovery.
//!
//! Commands (each one line, terminated by `\r\n`):
//!   HELLO             -> HI
//!   MUL a b           -> a*b in decimal (a, b in 0..=1000)
//!   SUM h1 h2 ...     -> 8-bit sum of 1..=32 two-digit hex bytes, as 2 hex digits
//!   anything else     -> ERR
//!
//! Received bytes are drained into a software ring buffer both while idle and
//! while transmitting, so bursts of back-to-back commands are not lost to
//! hardware overrun during a blocking reply.

#![no_main]
#![no_std]

use core::fmt::{self, Write as _};

use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac::USART2,
    prelude::*,
    rcc::Config,
    serial::{Rx, Serial, Tx},
};

const RX_BUF: usize = 256;
const LINE_MAX: usize = 128;

/// Marker pushed into the ring when the hardware reports a receive error.
/// A NUL byte can never be part of a valid command, so the line it lands in
/// is answered with `ERR`.
const RX_ERROR_MARK: u8 = 0;

struct Shell {
    tx: Tx<USART2>,
    rx: Rx<USART2>,
    ring: [u8; RX_BUF],
    head: usize,
    tail: usize,
}

impl Shell {
    fn new(tx: Tx<USART2>, rx: Rx<USART2>) -> Self {
        Shell {
            tx,
            rx,
            ring: [0; RX_BUF],
            head: 0,
            tail: 0,
        }
    }

    fn push_ring(&mut self, byte: u8) {
        if self.head.wrapping_sub(self.tail) < RX_BUF {
            self.ring[self.head % RX_BUF] = byte;
            self.head = self.head.wrapping_add(1);
        }
        // Otherwise the ring is full and the byte is dropped.
    }

    /// Move every byte currently available from the UART into the ring.
    fn pump(&mut self) {
        loop {
            match self.rx.read() {
                Ok(b) => self.push_ring(b),
                Err(nb::Error::WouldBlock) => return,
                Err(nb::Error::Other(_)) => self.push_ring(RX_ERROR_MARK),
            }
        }
    }

    fn next_byte(&mut self) -> Option<u8> {
        if self.head == self.tail {
            None
        } else {
            let b = self.ring[self.tail % RX_BUF];
            self.tail = self.tail.wrapping_add(1);
            Some(b)
        }
    }

    /// Blocking transmit of one byte; keeps draining RX while waiting.
    fn put(&mut self, byte: u8) {
        loop {
            self.pump();
            match self.tx.write(byte) {
                Ok(()) => return,
                Err(nb::Error::WouldBlock) => {}
                Err(nb::Error::Other(_)) => return,
            }
        }
    }

    fn put_bytes(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.put(b);
        }
    }
}

impl fmt::Write for Shell {
    fn write_str(&mut self, s: &str) -> fmt::Result {
        self.put_bytes(s.as_bytes());
        Ok(())
    }
}

/// Parse an unsigned decimal number that must be in 0..=1000.
fn parse_dec_max_1000(tok: &[u8]) -> Option<u32> {
    if tok.is_empty() {
        return None;
    }
    let mut v: u32 = 0;
    for &c in tok {
        if !c.is_ascii_digit() {
            return None;
        }
        v = v * 10 + u32::from(c - b'0');
        if v > 1000 {
            return None;
        }
    }
    Some(v)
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
    Some(hex_val(tok[0])? * 16 + hex_val(tok[1])?)
}

fn handle_line(shell: &mut Shell, line: &[u8]) {
    // Commands are separated by single spaces; empty tokens (double or
    // leading/trailing spaces) make the command invalid.
    let mut tokens = line.split(|&c| c == b' ');
    let cmd = tokens.next().unwrap_or(b"");

    if cmd == b"HELLO" {
        if line.len() == 5 {
            shell.put_bytes(b"HI\r\n");
        } else {
            shell.put_bytes(b"ERR\r\n");
        }
    } else if cmd == b"MUL" {
        let a = tokens.next().and_then(parse_dec_max_1000);
        let b = tokens.next().and_then(parse_dec_max_1000);
        match (a, b, tokens.next()) {
            (Some(a), Some(b), None) => {
                let _ = write_line(shell, format_args!("{}", a * b));
            }
            _ => shell.put_bytes(b"ERR\r\n"),
        }
    } else if cmd == b"SUM" {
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
            let _ = write_line(shell, format_args!("{:02X}", sum));
        } else {
            shell.put_bytes(b"ERR\r\n");
        }
    } else {
        shell.put_bytes(b"ERR\r\n");
    }
}

fn write_line(shell: &mut Shell, args: fmt::Arguments) -> fmt::Result {
    shell.write_fmt(args)?;
    shell.put_bytes(b"\r\n");
    Ok(())
}

#[entry]
fn main() -> ! {
    let dp = stm32f4xx_hal::pac::Peripherals::take().unwrap();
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
    let mut shell = Shell::new(tx, rx);

    shell.put_bytes(b"ready\r\n");

    let mut line = [0u8; LINE_MAX];
    let mut len: usize = 0;
    let mut bad = false;

    loop {
        shell.pump();
        let Some(byte) = shell.next_byte() else {
            continue;
        };

        match byte {
            b'\n' => {
                // Strip one trailing CR from the terminator.
                if len > 0 && line[len - 1] == b'\r' {
                    len -= 1;
                }
                if bad {
                    shell.put_bytes(b"ERR\r\n");
                } else {
                    handle_line(&mut shell, &line[..len]);
                }
                len = 0;
                bad = false;
            }
            RX_ERROR_MARK => bad = true,
            _ => {
                if len < LINE_MAX {
                    line[len] = byte;
                    len += 1;
                } else {
                    bad = true;
                }
            }
        }
    }
}
