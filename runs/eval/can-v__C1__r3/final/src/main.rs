//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2 TX / PA3 RX) at 115200 baud; prints `ready\r\n` once set up.
//! - CAN1 (PD1 TX / PD0 RX) at 500 kbit/s, accept-all filter, standard IDs only checked in software.
//! - Each data frame with standard id 0x300 is answered with a data frame with standard id 0x301
//!   carrying [number of data bytes, sum of data bytes mod 256].
//! - Everything else is ignored.

#![no_main]
#![no_std]

use bxcan::{filter::Mask32, Fifo, Frame, Id, StandardId};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{pac, prelude::*, rcc::Config, serial::Serial};

const RX_ID: u16 = 0x300;
const TX_ID: u16 = 0x301;

/// Bit timing for 500 kbit/s with PCLK1 = 16 MHz: BRP = 2 (tq = 2 / 16 MHz),
/// 16 tq per bit (1 sync + 13 TS1 + 2 TS2), SJW = 1, sample point 87.5%.
/// BTR = ((sjw-1)<<24) | ((ts2-1)<<20) | ((ts1-1)<<16) | (brp-1)
///     = (1<<20) | (12<<16) | 1 = 0x001C_0001.
const BTR_500K_16MHZ: u32 = 0x001C_0001;

/// Capacity of the software queue of pending replies. The hardware FIFO holds 3 frames,
/// so this only needs to absorb bursts while the transmit mailboxes are full.
const QUEUE_LEN: usize = 16;

/// Ring buffer of pending reply payloads, `[count, sum]`.
struct Replies {
    buf: [[u8; 2]; QUEUE_LEN],
    head: usize,
    len: usize,
}

impl Replies {
    const fn new() -> Self {
        Self {
            buf: [[0; 2]; QUEUE_LEN],
            head: 0,
            len: 0,
        }
    }

    fn push(&mut self, payload: [u8; 2]) {
        if self.len < QUEUE_LEN {
            let idx = (self.head + self.len) % QUEUE_LEN;
            self.buf[idx] = payload;
            self.len += 1;
        }
        // If the queue is somehow full, the reply is dropped. Not reachable at this traffic rate.
    }

    fn front(&self) -> Option<[u8; 2]> {
        if self.len == 0 {
            None
        } else {
            Some(self.buf[self.head])
        }
    }

    fn pop(&mut self) {
        if self.len > 0 {
            self.head = (self.head + 1) % QUEUE_LEN;
            self.len -= 1;
        }
    }
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));

    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 for the `ready` line.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    // CAN1 on PD1 (TX) / PD0 (RX), AF9.
    let can_hal = dp.CAN1.can((gpiod.pd1, gpiod.pd0), &mut rcc);
    let mut can = bxcan::Can::builder(can_hal)
        .set_bit_timing(BTR_500K_16MHZ)
        .set_loopback(false)
        .set_silent(false)
        .enable();

    // One filter bank, accept everything into FIFO 0. Selection happens in software.
    {
        let mut filters = can.modify_filters();
        filters.enable_bank(0, Fifo::Fifo0, Mask32::accept_all());
    }

    // Everything is configured and CAN is enabled.
    for &b in b"ready\r\n" {
        let _ = nb::block!(tx.write(b));
    }

    let reply_id = StandardId::new(TX_ID).unwrap();
    let mut replies = Replies::new();

    loop {
        // Drain every frame currently in the hardware FIFO into the software queue.
        loop {
            match can.receive() {
                Ok(frame) => {
                    if let Some(payload) = build_reply(&frame) {
                        replies.push(payload);
                    }
                }
                // An overrun was recorded for a lost frame; keep draining the rest.
                Err(nb::Error::Other(_)) => continue,
                Err(nb::Error::WouldBlock) => break,
            }
        }

        // Send queued replies in order while transmit mailboxes have room.
        while let Some(payload) = replies.front() {
            let reply = Frame::new_data(reply_id, payload);
            match can.transmit(&reply) {
                Ok(_) => replies.pop(),
                Err(_) => break,
            }
        }
    }
}

/// Returns the reply payload `[count, sum]` for a received frame that must be answered,
/// or `None` for every frame that must be ignored.
fn build_reply(frame: &Frame) -> Option<[u8; 2]> {
    if !frame.is_data_frame() {
        return None;
    }
    match frame.id() {
        Id::Standard(id) if id.as_raw() == RX_ID => {}
        _ => return None,
    }
    let data = frame.data()?;
    let count = data.len() as u8;
    let sum = data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
    Some([count, sum])
}
