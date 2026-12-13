//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2 TX / PA3 RX) at 115200 baud, prints `ready` once set up.
//! - CAN1 (PD1 TX / PD0 RX) at 500 kbit/s.
//! - A data frame with standard id 0x300 is answered with a data frame with
//!   standard id 0x301 carrying `[number of data bytes, sum of data bytes mod 256]`.
//! - All other frames (including extended-id frames and remote frames) are ignored.

#![no_main]
#![no_std]

use bxcan::{Data, Fifo, Frame, Id, StandardId, filter::Mask32};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{can::Can, pac, prelude::*, rcc::Config, serial::Serial};

const REQUEST_ID: u16 = 0x300;
const RESPONSE_ID: u16 = 0x301;

/// BTR for 500 kbit/s from the 16 MHz APB1 clock:
/// BRP = 2 (prescaler), 16 time quanta per bit, sample point at 87.5%.
const BTR_500K: u32 = 0x001C_0001;

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp
        .RCC
        .freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));

    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2: PA2 (TX), PA3 (RX), 115200 baud.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _) = serial.split();

    // CAN1: PD1 (TX), PD0 (RX), AF9.
    let can_hw = Can::new(
        dp.CAN1,
        (
            gpiod.pd1.into_alternate::<9>(),
            gpiod.pd0.into_alternate::<9>(),
        ),
        &mut rcc,
    );
    let mut can = bxcan::Can::builder(can_hw)
        .set_bit_timing(BTR_500K)
        .enable();

    // Accept every frame into FIFO0; the id is checked in software so that
    // extended-id and other frames are simply ignored.
    can.modify_filters()
        .enable_bank(0, Fifo::Fifo0, Mask32::accept_all());

    for &byte in b"ready\r\n" {
        let _ = nb::block!(tx.write(byte));
    }

    loop {
        let frame = match can.receive() {
            Ok(frame) => frame,
            Err(_) => continue,
        };

        let Id::Standard(id) = frame.id() else {
            continue;
        };
        if id.as_raw() != REQUEST_ID || !frame.is_data_frame() {
            continue;
        }
        let Some(data) = frame.data() else {
            continue;
        };

        let count = data.len() as u8;
        let sum = data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));

        let payload = Data::new(&[count, sum]).unwrap();
        let reply = Frame::new_data(StandardId::new(RESPONSE_ID).unwrap(), payload);
        let _ = nb::block!(can.transmit(&reply));
    }
}
