//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2 TX / PA3 RX) at 115200 baud, used for the `ready` line.
//! - CAN1 (PD1 TX / PD0 RX) at 500 kbit/s.
//! - Every standard data frame with id 0x300 is answered with a data frame
//!   with id 0x301 carrying `[number of data bytes, sum of data bytes mod 256]`.
//!   All other frames (including extended-id frames) are ignored.

#![no_main]
#![no_std]

use bxcan::{Fifo, Frame, Id, StandardId, filter::Mask32};
use cortex_m_rt::entry;
use nb::block;
use panic_halt as _;
use stm32f4xx_hal::{
    can::Can as HalCan,
    pac,
    prelude::*,
    rcc::Config,
    serial::{self, Serial},
};

const REQUEST_ID: u16 = 0x300;
const REPLY_ID: u16 = 0x301;

/// BTR for 500 kbit/s on a 16 MHz APB1 clock: BRP = 2 (prescaler 2),
/// 16 time quanta per bit, sample point at 87.5 %.
const BTR_500K: u32 = 0x001C_0001;

/// Replies waiting to be transmitted. Frames are answered strictly in order.
const QUEUE_LEN: usize = 16;

/// Fixed-size FIFO of `[count, sum]` reply payloads.
struct ReplyQueue {
    buf: [[u8; 2]; QUEUE_LEN],
    head: usize,
    len: usize,
}

impl ReplyQueue {
    const fn new() -> Self {
        Self {
            buf: [[0; 2]; QUEUE_LEN],
            head: 0,
            len: 0,
        }
    }

    fn push(&mut self, payload: [u8; 2]) -> bool {
        if self.len == QUEUE_LEN {
            return false;
        }
        let idx = (self.head + self.len) % QUEUE_LEN;
        self.buf[idx] = payload;
        self.len += 1;
        true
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

/// True for a standard-id data frame with id 0x300.
fn is_request(frame: &Frame) -> bool {
    frame.is_standard()
        && frame.is_data_frame()
        && matches!(frame.id(), Id::Standard(id) if id.as_raw() == REQUEST_ID)
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp
        .RCC
        .freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 console on PA2/PA3.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _) = serial.split();

    // CAN1 on PD1 (TX) / PD0 (RX), alternate function 9.
    let hal_can = HalCan::new(
        dp.CAN1,
        (
            gpiod.pd1.into_alternate::<9>(),
            gpiod.pd0.into_alternate::<9>(),
        ),
        &mut rcc,
    );
    let mut can = bxcan::Can::builder(hal_can)
        .set_bit_timing(BTR_500K)
        .enable();

    // Accept only standard data frames with id 0x300 into FIFO 0.
    {
        let mut filter = Mask32::frames_with_std_id(
            StandardId::new(REQUEST_ID).unwrap(),
            StandardId::MAX,
        );
        filter.data_frames_only();
        can.modify_filters().clear().enable_bank(0, Fifo::Fifo0, filter);
    }

    for &byte in b"ready\r\n" {
        block!(tx.write(byte)).ok();
    }

    let mut queue = ReplyQueue::new();

    loop {
        // Drain every received frame into the reply queue.
        while let Ok(frame) = can.receive() {
            if !is_request(&frame) {
                continue;
            }
            if let Some(data) = frame.data() {
                let count = data.len() as u8;
                let sum = data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
                queue.push([count, sum]);
            }
        }

        // Send replies one at a time so they leave in order with identical ids.
        if let Some(payload) = queue.front() {
            if can.is_transmitter_idle() {
                let reply = Frame::new_data(
                    StandardId::new(REPLY_ID).unwrap(),
                    payload,
                );
                if can.transmit(&reply).is_ok() {
                    queue.pop();
                }
            }
        }
    }
}
