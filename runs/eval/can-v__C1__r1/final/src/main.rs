//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2 TX / PA3 RX) at 115200 baud, used only for the `ready` line.
//! - CAN1 (PD1 TX / PD0 RX) at 500 kbit/s.
//! - A data frame with standard id 0x300 is answered with a data frame with
//!   standard id 0x301 carrying [number of data bytes, sum of data bytes mod 256].
//!   Every other frame (including extended ids and remote frames) is ignored.

#![no_main]
#![no_std]

use bxcan::{filter::Mask32, Fifo, Frame, Id, StandardId};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{can::Can as HalCan, pac, prelude::*, rcc::Config, serial};

/// Request id and reply id.
const REQUEST_ID: u16 = 0x300;
const REPLY_ID: u16 = 0x301;

/// Bit timing for 500 kbit/s with PCLK1 = 16 MHz (sysclk = HSI 16 MHz, no APB1 prescaler).
/// BRP = 2 -> tq = 2 / 16 MHz = 125 ns; 16 tq per bit -> 500 kbit/s.
/// SJW = 1 (field 0), TS1 = 13 (field 12), TS2 = 2 (field 1), BRP = 2 (field 1).
const CAN_BTR: u32 = (0 << 24) | (1 << 20) | (12 << 16) | 1;

/// Build the reply for a received frame, or `None` if the frame must be ignored.
fn reply_for(frame: &Frame) -> Option<Frame> {
    let is_request = matches!(frame.id(), Id::Standard(id) if id.as_raw() == REQUEST_ID);
    if !is_request || !frame.is_data_frame() {
        return None;
    }
    let data = frame.data()?;
    let count = data.len() as u8;
    let sum = data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));

    let payload = [count, sum];
    let payload = bxcan::Data::new(&payload)?;
    Some(Frame::new_data(StandardId::new(REPLY_ID)?, payload))
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 for the `ready` line.
    let serial = serial::Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    // CAN1: TX on PD1, RX on PD0 (AF9). Filters are set while CAN is still in
    // filter/init configuration; one bank, accept-all, to FIFO 0. The software
    // check in `reply_for` does the actual id selection.
    let hal_can = HalCan::new(dp.CAN1, (gpiod.pd1, gpiod.pd0), &mut rcc);
    let mut can = bxcan::Can::builder(hal_can)
        .set_bit_timing(CAN_BTR)
        .set_loopback(false)
        .set_silent(false)
        .leave_disabled();
    can.modify_filters()
        .enable_bank(0, Fifo::Fifo0, Mask32::accept_all());
    let _ = nb::block!(can.enable_non_blocking());

    // Everything is set up: announce readiness.
    for &byte in b"ready\r\n" {
        let _ = nb::block!(tx.write(byte));
    }

    loop {
        match can.receive() {
            Ok(frame) => {
                if let Some(reply) = reply_for(&frame) {
                    let _ = nb::block!(can.transmit(&reply));
                }
            }
            // No frame pending, or an overrun notice: nothing to answer.
            Err(nb::Error::WouldBlock) => {}
            Err(nb::Error::Other(_)) => {}
        }
    }
}
