//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 on PA2 (TX) / PA3 (RX) at 115200 baud, prints `ready` once set up.
//! - CAN1 on PD0 (RX) / PD1 (TX) at 500 kbit/s.
//! - For each data frame with standard id 0x300, replies with a data frame
//!   with standard id 0x301 carrying [number of data bytes, sum of data bytes mod 256].
//! - All other frames (including extended-id frames) are ignored.

#![no_main]
#![no_std]

use bxcan::{Fifo, Frame, Id, StandardId, filter::Mask32};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    can::CanExt,
    pac,
    prelude::*,
    rcc::Config,
    serial::Serial,
};

const REQUEST_ID: u16 = 0x300;
const REPLY_ID: u16 = 0x301;

/// BTR for 500 kbit/s with a 16 MHz APB1 clock:
/// prescaler 2, BS1 = 13 tq, BS2 = 2 tq, SJW = 1 tq (16 tq per bit).
const BTR_500K_16MHZ: u32 = 0x001C_0001;

/// Capacity of the software queue of pending replies.
const QUEUE_LEN: usize = 16;

/// Fixed-size FIFO of pending replies, each stored as (count, sum).
struct ReplyQueue {
    buf: [(u8, u8); QUEUE_LEN],
    head: usize,
    len: usize,
}

impl ReplyQueue {
    const fn new() -> Self {
        Self {
            buf: [(0, 0); QUEUE_LEN],
            head: 0,
            len: 0,
        }
    }

    fn push(&mut self, value: (u8, u8)) {
        if self.len == QUEUE_LEN {
            // Queue full: the reply is dropped.
            return;
        }
        let idx = (self.head + self.len) % QUEUE_LEN;
        self.buf[idx] = value;
        self.len += 1;
    }

    fn peek(&self) -> Option<(u8, u8)> {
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

/// Returns true if `frame` is a standard-id data frame with id 0x300.
fn is_request(frame: &Frame) -> bool {
    frame.is_data_frame()
        && matches!(frame.id(), Id::Standard(id) if id.as_raw() == REQUEST_ID)
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));

    // USART2 on PA2 / PA3.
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
    let (mut tx, _) = serial.split();

    // CAN1 on PD0 (RX) / PD1 (TX), alternate function 9.
    let gpiod = dp.GPIOD.split(&mut rcc);
    let can_tx = gpiod.pd1.into_alternate::<9>();
    let can_rx = gpiod.pd0.into_alternate::<9>();
    let hal_can = dp.CAN1.can((can_tx, can_rx), &mut rcc);

    let mut can = bxcan::Can::builder(hal_can)
        .set_bit_timing(BTR_500K_16MHZ)
        .enable();

    // Hardware filter: only standard data frames with id 0x300 reach FIFO 0.
    // The software check in `is_request` is kept as well.
    can.modify_filters().enable_bank(
        0,
        Fifo::Fifo0,
        Mask32::frames_with_std_id(
            StandardId::new(REQUEST_ID).unwrap(),
            StandardId::new(0x7FF).unwrap(),
        ),
    );

    for &byte in b"ready\r\n" {
        let _ = nb::block!(tx.write(byte));
    }

    let reply_id = StandardId::new(REPLY_ID).unwrap();
    let mut replies = ReplyQueue::new();

    loop {
        // Drain every received frame, queueing a reply for each request.
        loop {
            match can.receive() {
                Ok(frame) => {
                    if is_request(&frame) {
                        if let Some(data) = frame.data() {
                            let count = data.len() as u8;
                            let sum = data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
                            replies.push((count, sum));
                        }
                    }
                }
                Err(nb::Error::WouldBlock) => break,
                // A lost frame due to overrun: nothing to answer, keep going.
                Err(nb::Error::Other(_)) => continue,
            }
        }

        // Send queued replies in order while transmit mailboxes have room.
        while let Some((count, sum)) = replies.peek() {
            let reply = Frame::new_data(reply_id, [count, sum]);
            match can.transmit(&reply) {
                Ok(_) => replies.pop(),
                Err(_) => break,
            }
        }
    }
}
