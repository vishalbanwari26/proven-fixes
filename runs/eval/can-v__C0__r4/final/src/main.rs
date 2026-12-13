//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2 TX / PA3 RX) at 115200 baud, used for the `ready` banner.
//! - CAN1 (PD1 TX / PD0 RX) at 500 kbit/s.
//! - Every data frame with standard id 0x300 is answered with a data frame
//!   with standard id 0x301 carrying `[number of data bytes, sum of data bytes mod 256]`.
//!   All other frames (including extended-id frames and remote frames) are ignored.

#![no_main]
#![no_std]

use bxcan::{Fifo, Frame, Id, Mask32, StandardId};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{can::CanExt, pac, prelude::*, rcc::Config, serial::Serial};

/// Standard id of the request frames we answer.
const REQUEST_ID: u16 = 0x300;
/// Standard id of the response frames we send.
const RESPONSE_ID: u16 = 0x301;

/// CAN_BTR value for 500 kbit/s with a 16 MHz APB1 clock:
/// BRP = 2 (prescaler 2 -> 8 MHz time quanta), 16 tq per bit
/// (1 sync + 13 before sample point + 2 after), SJW = 1 tq.
/// Sample point = 14/16 = 87.5 %.
const CAN_BTR_500K_AT_16MHZ: u32 = (0 << 24) // SJW - 1
    | (1 << 20) // TS2 - 1  (2 tq)
    | (12 << 16) // TS1 - 1  (13 tq)
    | 1; // BRP - 1  (prescaler 2)

/// Returns true for data frames with standard id 0x300.
fn is_request(frame: &Frame) -> bool {
    frame.is_standard()
        && frame.is_data_frame()
        && matches!(frame.id(), Id::Standard(id) if id.as_raw() == REQUEST_ID)
}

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

    // CAN1 on PD1 (TX, AF9) / PD0 (RX, AF9).
    let can_pins = (
        gpiod.pd1.into_alternate::<9>(),
        gpiod.pd0.into_alternate::<9>(),
    );
    let hal_can = dp.CAN1.can(can_pins, &mut rcc);

    // Bit timing, leave init mode and wait for bus sync.
    let mut can = bxcan::Can::builder(hal_can)
        .set_bit_timing(CAN_BTR_500K_AT_16MHZ)
        .enable();

    // Accept only data frames with standard id 0x300 into FIFO 0.
    let request_id = StandardId::new(REQUEST_ID).unwrap();
    let mut request_mask = Mask32::frames_with_std_id(request_id, StandardId::MAX);
    request_mask.data_frames_only();
    can.modify_filters()
        .enable_bank(0, Fifo::Fifo0, request_mask);

    // Everything is set up.
    for &byte in b"ready\r\n" {
        let _ = nb::block!(tx.write(byte));
    }

    let response_id = StandardId::new(RESPONSE_ID).unwrap();

    loop {
        let frame = match can.receive() {
            Ok(frame) => frame,
            // Nothing pending, or an overrun (frame lost): keep polling.
            Err(nb::Error::WouldBlock) | Err(nb::Error::Other(_)) => continue,
        };

        if !is_request(&frame) {
            continue;
        }
        let Some(data) = frame.data() else {
            continue;
        };

        let count = data.len() as u8;
        let sum = data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));

        let response = Frame::new_data(response_id, [count, sum]);
        let _ = nb::block!(can.transmit(&response));
    }
}
