//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2 TX / PA3 RX) at 115200 baud, prints `ready` once set up.
//! - CAN1 (PD0 RX / PD1 TX) at 500 kbit/s.
//! - A data frame with standard id 0x300 is answered with a data frame with
//!   standard id 0x301 carrying [number of data bytes, sum of data bytes mod 256].
//!   Every other frame is ignored.

#![no_main]
#![no_std]

use bxcan::filter::Mask32;
use bxcan::{Fifo, Frame, Id, StandardId};
use cortex_m_rt::entry;
use nb::block;
use panic_halt as _;
use stm32f4xx_hal::{can::CanExt, pac, prelude::*, rcc::Config, serial::Serial};

const REQUEST_ID: u16 = 0x300;
const REPLY_ID: u16 = 0x301;

/// Bit timing register for 500 kbit/s with APB1 = 16 MHz (HSI, no APB prescaler):
/// - BRP = 1      -> prescaler 2, time quantum = 125 ns (8 MHz)
/// - TS1 = 12     -> 13 tq in segment 1
/// - TS2 = 1      -> 2 tq in segment 2
/// - SJW = 0      -> 1 tq resynchronisation jump width
/// Total 1 + 13 + 2 = 16 tq per bit => 16 * 125 ns = 2 us => 500 kbit/s, 87.5 % sample point.
const BTR_500K_APB1_16MHZ: u32 = 1 | (12 << 16) | (1 << 20);

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 console.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    // CAN1 on PD1 (TX) / PD0 (RX), 500 kbit/s.
    let can = dp.CAN1.can((gpiod.pd1, gpiod.pd0), &mut rcc);
    let mut can = bxcan::Can::builder(can)
        .set_bit_timing(BTR_500K_APB1_16MHZ)
        .enable();

    // Accept everything into FIFO 0; frames are filtered in software so that
    // extended ids, remote frames and other standard ids are ignored.
    let mut filters = can.modify_filters();
    filters.enable_bank(0, Fifo::Fifo0, Mask32::accept_all());
    drop(filters);

    for &byte in b"ready\r\n" {
        let _ = block!(tx.write(byte));
    }

    loop {
        let frame: Frame = match can.receive() {
            Ok(frame) => frame,
            // Nothing pending, or a frame was lost to FIFO overrun: keep polling.
            Err(_) => continue,
        };

        if !frame.is_data_frame() {
            continue;
        }
        match frame.id() {
            Id::Standard(id) if id.as_raw() == REQUEST_ID => {}
            _ => continue,
        }
        let data = match frame.data() {
            Some(data) => data,
            None => continue,
        };
        let bytes: &[u8] = data;

        let count = bytes.len() as u8;
        let sum = bytes.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));

        let reply = Frame::new_data(
            StandardId::new(REPLY_ID).unwrap(),
            [count, sum],
        );

        // Keep replies in order: only queue a new reply once the previous one
        // has left the transmit mailboxes, so mailbox reuse cannot reorder them.
        while !can.is_transmitter_idle() {}
        let _ = block!(can.transmit(&reply));
    }
}
