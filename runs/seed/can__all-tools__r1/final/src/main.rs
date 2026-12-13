//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2/PA3) at 115200 baud, prints `ready\r\n` once set up.
//! - CAN1 (PD0 = RX, PD1 = TX) at 500 kbit/s.
//! - Every data frame with standard id 0x100 is answered with a data frame
//!   with standard id 0x101 carrying the same bytes in reverse order.
//!   All other frames (including extended ids and remote frames) are ignored.

#![no_main]
#![no_std]

use bxcan::filter::Mask32;
use bxcan::{Data, Fifo, Frame, Id, StandardId};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{can::Can, pac, prelude::*, rcc::Config, serial::Serial};

/// Bit timing for 500 kbit/s with APB1 = 16 MHz:
/// BRP = 1 (prescaler 2) -> 8 MHz time quanta, 16 tq per bit
/// (1 sync + 11 before sample point + 4 after), SJW = 1 tq.
const BTR_500K_16MHZ: u32 = (3 << 20) | (10 << 16) | 1;

const REQUEST_ID: u16 = 0x100;
const REPLY_ID: u16 = 0x101;

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 on PA2 (TX) / PA3 (RX).
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _) = serial.split();

    // CAN1 on PD1 (TX) / PD0 (RX), AF9.
    let can_tx = gpiod.pd1.into_alternate::<9>();
    let can_rx = gpiod.pd0.into_alternate::<9>();
    let mut can = bxcan::Can::builder(Can::new(dp.CAN1, (can_tx, can_rx), &mut rcc))
        .set_bit_timing(BTR_500K_16MHZ)
        .enable();

    // Accept only data/remote frames with standard id 0x100 into FIFO 0.
    // Extended frames never match (IDE bit is part of the mask), and
    // data-frame-ness is checked again in the receive loop.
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

    loop {
        let frame = match can.receive() {
            Ok(frame) => frame,
            // Nothing pending, or an overrun happened: just keep polling.
            Err(_) => continue,
        };

        if !frame.is_data_frame() || frame.is_extended() {
            continue;
        }
        match frame.id() {
            Id::Standard(id) if id.as_raw() == REQUEST_ID => {}
            _ => continue,
        }
        let Some(data) = frame.data() else {
            continue;
        };

        let len = data.len();
        if len == 0 || len > 8 {
            continue;
        }
        let mut reversed = [0u8; 8];
        for (i, b) in data.iter().rev().enumerate() {
            reversed[i] = *b;
        }

        let Some(reply_data) = Data::new(&reversed[..len]) else {
            continue;
        };
        let reply_id = StandardId::new(REPLY_ID).unwrap();
        let reply = Frame::new_data(reply_id, reply_data);
        let _ = nb::block!(can.transmit(&reply));
    }
}
