//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 on PA2 (TX) / PA3 (RX) at 115200 baud, used to print `ready`.
//! - CAN1 on PD1 (TX) / PD0 (RX) at 500 kbit/s.
//! - Every data frame with standard id 0x300 is answered with a data frame
//!   with standard id 0x301 carrying `[number of data bytes, sum of data bytes mod 256]`.

#![no_main]
#![no_std]

use bxcan::{filter::Mask32, Fifo, Frame, Id, StandardId};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{can::CanExt, pac, prelude::*, rcc::Config, serial::Serial};

/// Standard identifier of the request frames we answer.
const REQUEST_ID: u16 = 0x300;
/// Standard identifier of the response frames we send.
const RESPONSE_ID: u16 = 0x301;

/// bxCAN BTR value for 500 kbit/s with a 16 MHz APB1 clock (HSI, no prescaler):
/// - BRP  = 1   -> prescaler 2, time quantum = 8 MHz
/// - TS1  = 12  -> 13 tq
/// - TS2  = 1   -> 2 tq
/// - SJW  = 0   -> 1 tq
/// Bit length = 1 (sync) + 13 + 2 = 16 tq -> 8 MHz / 16 = 500 kbit/s, sample point 87.5 %.
const BTR_500K_AT_16MHZ: u32 = (0 << 24) | (1 << 20) | (12 << 16) | 1;

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 console.
    let tx = gpioa.pa2;
    let rx = gpioa.pa3;

    let serial = Serial::new(
        dp.USART2,
        (tx, rx),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();

    let (mut tx, _) = serial.split();

    // CAN1 on PD1 (TX) / PD0 (RX), alternate function 9.
    let can_pins = (
        gpiod.pd1.into_alternate::<9>(),
        gpiod.pd0.into_alternate::<9>(),
    );
    let hal_can = dp.CAN1.can(can_pins, &mut rcc);

    let mut can = bxcan::Can::builder(hal_can)
        .set_bit_timing(BTR_500K_AT_16MHZ)
        .enable();

    // Accept only data frames with standard id 0x300. Extended frames never match
    // a standard-id filter (IDE is part of the mask), and remote frames are excluded.
    let mut request_filter = Mask32::frames_with_std_id(
        StandardId::new(REQUEST_ID).unwrap(),
        StandardId::new(0x7FF).unwrap(),
    );
    request_filter.data_frames_only();
    can.modify_filters()
        .clear()
        .enable_bank(0, Fifo::Fifo0, request_filter);

    // Everything is set up.
    for &byte in b"ready\r\n" {
        let _ = nb::block!(tx.write(byte));
    }

    let response_id = Id::Standard(StandardId::new(RESPONSE_ID).unwrap());
    let request_id = Id::Standard(StandardId::new(REQUEST_ID).unwrap());

    loop {
        // Err covers both "nothing pending" and "a frame was lost to FIFO overrun";
        // in neither case is there a frame to answer.
        let frame = match can.receive() {
            Ok(frame) => frame,
            Err(_) => continue,
        };

        // Remote frames have no payload, extended ids are a different Id variant.
        if frame.id() != request_id {
            continue;
        }
        let Some(data) = frame.data() else {
            continue;
        };
        let bytes: &[u8] = data;

        let count = bytes.len() as u8;
        let sum = bytes.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));

        let response = Frame::new_data(response_id, [count, sum]);
        let _ = nb::block!(can.transmit(&response));
    }
}
