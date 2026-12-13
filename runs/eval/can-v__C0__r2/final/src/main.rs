//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 on PA2 (TX) / PA3 (RX) at 115200 baud, used for the `ready` banner.
//! - CAN1 on PD0 (RX) / PD1 (TX) at 500 kbit/s.
//! - Every data frame with standard id 0x300 is answered with a data frame
//!   on standard id 0x301 carrying `[number_of_data_bytes, sum_of_data_bytes mod 256]`.
//!   All other frames are ignored.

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

/// Standard identifier of the frames we answer.
const REQUEST_ID: u16 = 0x300;
/// Standard identifier of our reply frames.
const RESPONSE_ID: u16 = 0x301;

/// CAN bit timing for 500 kbit/s with APB1 = 16 MHz.
///
/// BRP = 1 (prescaler 2) gives an 8 MHz time quantum. A bit is 16 quanta:
/// 1 (sync) + 13 (TS1) + 2 (TS2). SJW = 1. Register fields store value - 1
/// for BRP, TS1 and TS2, so the register value is:
/// SJW field 0 << 24 | TS2 field 1 << 20 | TS1 field 12 << 16 | BRP field 1.
const BTR_500K_16MHZ: u32 = (0 << 24) | (1 << 20) | (12 << 16) | 1;

/// Builds the reply for a received frame, or `None` if the frame must be ignored.
fn make_reply(frame: &Frame) -> Option<Frame> {
    // Only standard-id data frames with the request id are answered.
    if !frame.is_data_frame() || !frame.is_standard() {
        return None;
    }
    let id = match frame.id() {
        Id::Standard(id) => id,
        Id::Extended(_) => return None,
    };
    if id.as_raw() != REQUEST_ID {
        return None;
    }

    // Data frames carry 0 to 8 bytes; the task says 1 to 8.
    let data = frame.data()?;
    let count = data.len() as u8;
    let sum = data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));

    let reply_id = StandardId::new(RESPONSE_ID)?;
    Some(Frame::new_data(reply_id, [count, sum]))
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp
        .RCC
        .freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));

    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 for the banner.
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
    let can_rx = gpiod.pd0.into_alternate::<9>();
    let can_tx = gpiod.pd1.into_alternate::<9>();
    let can = dp.CAN1.can((can_tx, can_rx), &mut rcc);
    let mut can = bxcan::Can::builder(can)
        .set_bit_timing(BTR_500K_16MHZ)
        .enable();

    // bxcan receives nothing without an enabled filter bank. Accept everything
    // and filter in software so that the rules in `make_reply` are the only rules.
    can.modify_filters()
        .enable_bank(0, Fifo::Fifo0, Mask32::accept_all());

    // Setup is complete.
    for &byte in b"ready\r\n" {
        let _ = nb::block!(tx.write(byte));
    }

    loop {
        // Overrun errors mean a frame was lost in the hardware FIFO; skip them.
        if let Ok(frame) = nb::block!(can.receive()) {
            if let Some(reply) = make_reply(&frame) {
                let _ = nb::block!(can.transmit(&reply));
            }
        }
    }
}
