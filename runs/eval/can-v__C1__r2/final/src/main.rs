//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2 TX, PA3 RX) at 115200 baud, prints `ready` once CAN1 is up.
//! - CAN1 (PD1 TX, PD0 RX) at 500 kbit/s.
//! - A standard data frame with id 0x300 is answered with a data frame with
//!   id 0x301 carrying `[number of data bytes, sum of data bytes mod 256]`.
//!   All other frames (including extended-id and remote frames) are ignored.

#![no_main]
#![no_std]

use bxcan::filter::Mask32;
use bxcan::{Fifo, Frame, Id, StandardId};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{pac, prelude::*, rcc::Config, serial};

/// Standard id of the request frames we answer.
const REQUEST_ID: u16 = 0x300;
/// Standard id of the reply frames we send.
const REPLY_ID: u16 = 0x301;

const CAN_BITRATE: u32 = 500_000;
/// Time quanta per bit: 1 (sync) + TS1 + TS2.
const CAN_TQ_PER_BIT: u32 = 16;
const CAN_TS1: u32 = 13;
const CAN_TS2: u32 = 2;
const CAN_SJW: u32 = 1;

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));

    // USART2 on PA2 (TX) / PA3 (RX).
    let gpioa = dp.GPIOA.split(&mut rcc);
    let tx_pin = gpioa.pa2;
    let rx_pin = gpioa.pa3;
    let serial = serial::Serial::new(
        dp.USART2,
        (tx_pin, rx_pin),
        serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _) = serial.split();

    // CAN1 on PD1 (TX) / PD0 (RX).
    let gpiod = dp.GPIOD.split(&mut rcc);
    let can_tx = gpiod.pd1;
    let can_rx = gpiod.pd0;
    let can_periph = dp.CAN1.can((can_tx, can_rx), &mut rcc);

    // Bit timing: BRP = PCLK1 / (bitrate * tq), BTR = (SJW-1)<<24 | (TS2-1)<<20 | (TS1-1)<<16 | (BRP-1).
    let pclk1 = rcc.clocks.pclk1().raw();
    let brp = pclk1 / (CAN_BITRATE * CAN_TQ_PER_BIT);
    let btr: u32 = ((CAN_SJW - 1) << 24)
        | ((CAN_TS2 - 1) << 20)
        | ((CAN_TS1 - 1) << 16)
        | (brp - 1);

    let mut can = bxcan::Can::builder(can_periph)
        .set_bit_timing(btr)
        .enable();

    // Single filter bank, accept everything into FIFO 0. Frames are selected in software.
    let mut filters = can.modify_filters();
    filters.enable_bank(0, Fifo::Fifo0, Mask32::accept_all());
    drop(filters);

    // Everything is set up: announce readiness.
    for &byte in b"ready\r\n" {
        let _ = nb::block!(tx.write(byte));
    }

    loop {
        let frame = match can.receive() {
            Ok(frame) => frame,
            // Nothing pending, or a frame was lost to FIFO overrun: nothing to answer.
            Err(nb::Error::WouldBlock) | Err(nb::Error::Other(_)) => continue,
        };

        // Only standard-id data frames with id 0x300 get a reply.
        let Id::Standard(id) = frame.id() else {
            continue;
        };
        if id.as_raw() != REQUEST_ID {
            continue;
        }
        let Some(data) = frame.data() else {
            continue;
        };

        let count = data.len() as u8;
        let sum = data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));

        let reply_id = StandardId::new(REPLY_ID).unwrap();
        let reply = Frame::new_data(reply_id, [count, sum]);
        let _ = nb::block!(can.transmit(&reply));
    }
}
