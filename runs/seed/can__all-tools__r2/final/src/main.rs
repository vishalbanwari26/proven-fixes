//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2 TX / PA3 RX) at 115200 baud, used for the `ready` banner.
//! - CAN1 (PD1 TX / PD0 RX) at 500 kbit/s with the 16 MHz HSI clock (APB1 = 16 MHz).
//! - A data frame with standard id 0x100 is answered with a data frame with
//!   standard id 0x101 carrying the same bytes in reverse order. Everything else
//!   is ignored.

#![no_main]
#![no_std]

use bxcan::filter::Mask32;
use bxcan::{Data, Fifo, Frame, Id, StandardId};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{can::CanExt, pac, prelude::*, rcc::Config, serial::Serial};

/// BTR for 500 kbit/s from a 16 MHz APB1 clock:
/// BRP = 2 (tq = 125 ns), SJW = 1, BS1 = 13 tq, BS2 = 2 tq -> 16 tq/bit, sample point 87.5 %.
const BTR_500K_16MHZ: u32 = (0 << 24) | (1 << 20) | (12 << 16) | 1;

const REQUEST_ID: u16 = 0x100;
const REPLY_ID: u16 = 0x101;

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
    let (mut console, _) = serial.split();

    // CAN1 on PD1 (TX) / PD0 (RX), alternate function 9.
    let can_tx = gpiod.pd1.into_alternate::<9>();
    let can_rx = gpiod.pd0.into_alternate::<9>();
    let hal_can = dp.CAN1.can((can_tx, can_rx), &mut rcc);

    let mut can = bxcan::Can::builder(hal_can)
        .set_bit_timing(BTR_500K_16MHZ)
        .enable();

    // Accept everything into FIFO 0; frames are selected in software below.
    can.modify_filters()
        .enable_bank(0, Fifo::Fifo0, Mask32::accept_all());

    for &byte in b"ready\r\n" {
        let _ = nb::block!(console.write(byte));
    }

    let request = Id::Standard(StandardId::new(REQUEST_ID).unwrap());

    loop {
        let frame = match can.receive() {
            Ok(frame) => frame,
            Err(_) => continue,
        };

        // Only standard-id data frames with id 0x100 are answered.
        if !frame.is_data_frame() || frame.id() != request {
            continue;
        }
        let Some(data) = frame.data() else {
            continue;
        };

        let len = data.len();
        let mut reversed = [0u8; 8];
        for i in 0..len {
            reversed[i] = data[len - 1 - i];
        }

        let reply = Frame::new_data(
            StandardId::new(REPLY_ID).unwrap(),
            Data::new(&reversed[..len]).unwrap(),
        );
        let _ = nb::block!(can.transmit(&reply));
    }
}
