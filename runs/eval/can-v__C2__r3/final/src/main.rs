//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 on PA2/PA3 at 115200 baud, used to print `ready`.
//! - CAN1 on PD0 (RX) / PD1 (TX) at 500 kbit/s.
//! - Each data frame with standard id 0x300 is answered with a data frame
//!   with standard id 0x301 carrying [number of data bytes, sum mod 256].
//! - All other frames (including extended-id frames) are ignored.

#![no_main]
#![no_std]

use bxcan::{Data, Fifo, Frame, Id, StandardId, filter::Mask32};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{can::Can as HalCan, pac, prelude::*, rcc::Config, serial::Serial};

/// Request identifier (standard, 11-bit).
const REQUEST_ID: u16 = 0x300;
/// Response identifier (standard, 11-bit).
const RESPONSE_ID: u16 = 0x301;

/// CAN bit timing for 500 kbit/s with a 16 MHz APB1 clock:
/// prescaler 2 (8 MHz time quanta), BS1 = 13, BS2 = 2, SJW = 1
/// -> 16 time quanta per bit, sample point at 87.5 %.
const CAN_BTR_500K: u32 = 0x001C_0001;

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));

    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 console on PA2 (TX) / PA3 (RX).
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut console_tx, _console_rx) = serial.split();

    // CAN1 on PD1 (TX) / PD0 (RX), alternate function 9.
    let can_tx = gpiod.pd1.into_alternate::<9>();
    let can_rx = gpiod.pd0.into_alternate::<9>();
    let hal_can = HalCan::new(dp.CAN1, (can_tx, can_rx), &mut rcc);

    let mut can = bxcan::Can::builder(hal_can)
        .set_bit_timing(CAN_BTR_500K)
        .enable();

    // Accept all frames into FIFO 0; the software filter below selects
    // the frames we care about (so extended-id frames are seen and ignored).
    can.modify_filters()
        .enable_bank(0, Fifo::Fifo0, Mask32::accept_all());

    // Setup complete.
    for &byte in b"ready\r\n" {
        let _ = nb::block!(console_tx.write(byte));
    }

    let request_id = StandardId::new(REQUEST_ID).unwrap();
    let response_id = StandardId::new(RESPONSE_ID).unwrap();

    loop {
        match can.receive() {
            Ok(frame) => {
                if !frame.is_data_frame() || frame.id() != Id::Standard(request_id) {
                    continue;
                }
                let payload: &[u8] = match frame.data() {
                    Some(data) => data,
                    None => continue,
                };
                let count = payload.len() as u8;
                let sum = payload.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
                let reply = Frame::new_data(
                    response_id,
                    Data::new(&[count, sum]).unwrap(),
                );
                let _ = nb::block!(can.transmit(&reply));
            }
            // Nothing pending, or a frame was lost to overrun: keep polling.
            Err(_) => {}
        }
    }
}
