//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 on PA2/PA3 at 115200 baud; prints `ready\r\n` once set up.
//! - CAN1 on PD0 (RX) / PD1 (TX) at 500 kbit/s.
//! - A data frame with standard id 0x300 is answered with a data frame with
//!   standard id 0x301 carrying [number of data bytes, sum of data bytes mod 256].
//! - Every other frame (including extended-id frames) is ignored.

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
    serial::Serial,
};

const REQUEST_ID: u16 = 0x300;
const RESPONSE_ID: u16 = 0x301;

/// 500 kbit/s with APB1 = 16 MHz: BRP = 2 (raw 1), BS1 = 13, BS2 = 2, SJW = 1.
/// Bit time = 16 tq, so 16 MHz / (2 * 16) = 500 kbit/s.
const BTR_500K_16MHZ: u32 = 0x001C_0001;

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();

    let mut rcc = dp
        .RCC
        .freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));

    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2: PA2 (TX) / PA3 (RX).
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut uart_tx, _uart_rx) = serial.split();

    // CAN1: PD1 (TX) / PD0 (RX), alternate function 9.
    let can_tx = gpiod.pd1.into_alternate::<9>();
    let can_rx = gpiod.pd0.into_alternate::<9>();
    let hal_can = dp.CAN1.can((can_tx, can_rx), &mut rcc);

    let mut can = bxcan::Can::builder(hal_can)
        .set_bit_timing(BTR_500K_16MHZ)
        .enable();

    // Accept only data frames with standard id 0x300 into FIFO 0.
    // Extended frames are rejected by the mask (IDE must be 0).
    let request_id = StandardId::new(REQUEST_ID).unwrap();
    can.modify_filters()
        .clear()
        .enable_bank(0, Fifo::Fifo0, Mask32::frames_with_std_id(request_id, StandardId::MAX));

    for &byte in b"ready\r\n" {
        let _ = nb::block!(uart_tx.write(byte));
    }

    let response_id = StandardId::new(RESPONSE_ID).unwrap();

    loop {
        let frame = match can.receive() {
            Ok(frame) => frame,
            Err(_) => continue, // WouldBlock, or an overrun we can ignore.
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

        let count = data.len() as u8;
        let sum = data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));
        let payload = [count, sum];
        let response = Frame::new_data(response_id, Data::new(&payload).unwrap());

        // Send responses strictly in order: wait for the request to be queued,
        // then for the transmitter to go idle before handling the next frame.
        let _ = nb::block!(can.transmit(&response));
        while !can.is_transmitter_idle() {}
    }
}
