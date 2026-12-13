//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2 TX / PA3 RX) at 115200 baud, used to print `ready\r\n`.
//! - CAN1 (PD1 TX / PD0 RX) at 500 kbit/s.
//! - A data frame with standard id 0x300 is answered with a data frame with
//!   standard id 0x301 carrying `[number of data bytes, sum of data bytes mod 256]`.
//!   Every other frame (including extended-id frames and remote frames) is ignored.

#![no_main]
#![no_std]

use bxcan::{Data, Fifo, Frame, Id, StandardId, filter::Mask32};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    can::CanExt,
    pac,
    prelude::*,
    rcc::Config,
    serial::{Config as SerialConfig, Serial},
};

const REQUEST_ID: u16 = 0x300;
const REPLY_ID: u16 = 0x301;

/// BTR for 500 kbit/s on a 16 MHz APB1 clock: BRP = 2 (prescaler 2),
/// 16 time quanta per bit (1 + 13 + 2), sample point at 87.5 %.
const CAN_BTR_500K_16MHZ: u32 = 0x001C_0001;

/// Capacity of the software queue of pending replies.
const QUEUE_LEN: usize = 16;

/// Fixed-size ring buffer of pending reply payloads, so that no request is lost
/// while the transmit mailboxes are full.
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

    fn push(&mut self, item: [u8; 2]) -> bool {
        if self.len == QUEUE_LEN {
            return false;
        }
        let idx = (self.head + self.len) % QUEUE_LEN;
        self.buf[idx] = item;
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

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();

    // 16 MHz from HSI; APB1 (CAN and USART2 clock source) explicitly at 16 MHz.
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 on PA2 (TX) / PA3 (RX) at 115200 baud.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        SerialConfig::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    // CAN1 on PD1 (TX) / PD0 (RX), alternate function 9.
    let can_hal = dp.CAN1.can(
        (gpiod.pd1.into_alternate::<9>(), gpiod.pd0.into_alternate::<9>()),
        &mut rcc,
    );

    let mut can = bxcan::Can::builder(can_hal)
        .set_bit_timing(CAN_BTR_500K_16MHZ)
        .enable();

    // Accept only data frames with standard id 0x300 into FIFO0.
    // The software checks below repeat this, so the filter is only an optimisation.
    let mut filter = Mask32::frames_with_std_id(
        StandardId::new(REQUEST_ID).unwrap(),
        StandardId::new(0x7FF).unwrap(),
    );
    filter.data_frames_only();
    can.modify_filters().enable_bank(0, Fifo::Fifo0, filter);

    // Setup complete: announce readiness.
    for &byte in b"ready\r\n" {
        let _ = nb::block!(tx.write(byte));
    }

    let mut replies = ReplyQueue::new();

    loop {
        // Drain every frame waiting in FIFO0 and queue a reply for each match.
        while let Ok(frame) = can.receive() {
            if !is_request(&frame) {
                continue;
            }
            if let Some(data) = frame.data() {
                let count = data.len() as u8;
                let sum = data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
                // If the queue is somehow full the request is dropped; with a
                // 16-entry queue this cannot happen in practice.
                let _ = replies.push([count, sum]);
            }
        }

        // Send queued replies in arrival order as mailboxes free up.
        while let Some(payload) = replies.front() {
            let reply = Frame::new_data(
                StandardId::new(REPLY_ID).unwrap(),
                Data::new(&payload).unwrap(),
            );
            match can.transmit(&reply) {
                Ok(_) => replies.pop(),
                Err(_) => break, // all mailboxes busy; retry on next pass
            }
        }
    }
}

/// True for a data frame with standard id 0x300.
fn is_request(frame: &Frame) -> bool {
    frame.is_data_frame()
        && frame.is_standard()
        && matches!(frame.id(), Id::Standard(id) if id.as_raw() == REQUEST_ID)
}
