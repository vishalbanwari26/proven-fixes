//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2/PA3) at 115200 baud, prints `ready\r\n` once set up.
//! - CAN1 (PD0 RX / PD1 TX, AF9) at 500 kbit/s.
//! - Each data frame with standard id 0x300 is answered with a data frame
//!   with standard id 0x301 carrying [number of data bytes, sum of data bytes mod 256].
//!   All other frames (including extended ids and remote frames) are ignored.

#![no_main]
#![no_std]

use bxcan::{filter::Mask32, Fifo, Frame, Id, StandardId};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{can::CanExt, pac, prelude::*, rcc::Config, serial::Serial};

const RX_ID: u16 = 0x300;
const TX_ID: u16 = 0x301;

/// Bit timing for 500 kbit/s from a 16 MHz APB1 clock:
/// prescaler 2 (BRP = 1), 16 time quanta per bit (BS1 = 13, BS2 = 2), SJW = 1.
const BTR_500K: u32 = 0x001C_0001;

/// Capacity of the pending-response queue. Responses are sent in arrival order.
const QUEUE_LEN: usize = 16;

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2: PA2 = TX, PA3 = RX, 115200 baud.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _) = serial.split();

    // CAN1: PD1 = TX, PD0 = RX, alternate function 9.
    let can_tx = gpiod.pd1.into_alternate::<9>();
    let can_rx = gpiod.pd0.into_alternate::<9>();
    let mut can = bxcan::Can::builder(dp.CAN1.can((can_tx, can_rx), &mut rcc))
        .set_bit_timing(BTR_500K)
        .enable();

    // Accept only data frames with standard id 0x300 (exact match, IDE = 0, RTR = 0).
    let mut filter = Mask32::frames_with_std_id(
        StandardId::new(RX_ID).unwrap(),
        StandardId::MAX,
    );
    filter.data_frames_only();
    can.modify_filters().enable_bank(0, Fifo::Fifo0, filter);

    for &byte in b"ready\r\n" {
        let _ = nb::block!(tx.write(byte));
    }

    // Pending responses: [count, sum] pairs, sent in order.
    let mut queue = [[0u8; 2]; QUEUE_LEN];
    let mut head = 0usize;
    let mut len = 0usize;

    loop {
        // Drain every frame the hardware FIFO has received.
        while let Ok(frame) = can.receive() {
            if let Some(reply) = build_reply(&frame) {
                if len < QUEUE_LEN {
                    queue[(head + len) % QUEUE_LEN] = reply;
                    len += 1;
                }
            }
        }

        // Send the oldest pending response if a transmit mailbox is free.
        if len > 0 {
            let response = Frame::new_data(StandardId::new(TX_ID).unwrap(), queue[head]);
            if can.transmit(&response).is_ok() {
                head = (head + 1) % QUEUE_LEN;
                len -= 1;
            }
        }
    }
}

/// Returns the reply payload `[count, sum]` for a data frame with id 0x300, or `None`
/// for any other frame.
fn build_reply(frame: &Frame) -> Option<[u8; 2]> {
    match frame.id() {
        Id::Standard(id) if id.as_raw() == RX_ID && frame.is_data_frame() => {
            let data = frame.data()?;
            let count = data.len() as u8;
            let sum = data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
            Some([count, sum])
        }
        _ => None,
    }
}
