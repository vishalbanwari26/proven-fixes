//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2 TX / PA3 RX) at 115200 baud, used for the `ready` banner.
//! - CAN1 (PD1 TX / PD0 RX) at 500 kbit/s.
//! - Every data frame with standard id 0x100 is answered with a data frame
//!   with standard id 0x101 carrying the same bytes in reverse order.
//!   All other frames (including extended ids) are ignored.

#![no_main]
#![no_std]

use bxcan::{filter::Mask32, Data, Fifo, Frame, Id, StandardId};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{can::CanExt, pac, prelude::*, rcc::Config, serial::Serial};

const RX_ID: u16 = 0x100;
const TX_ID: u16 = 0x101;

/// Writes every byte of `$s` to the serial port `$tx`, blocking until sent.
macro_rules! put {
    ($tx:expr, $s:expr) => {
        for &b in $s {
            let _ = nb::block!($tx.write(b));
        }
    };
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    // HSI 16 MHz, no APB prescaler: APB1 (CAN1 clock) = 16 MHz.
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 on PA2/PA3 at 115200 baud.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _) = serial.split();

    // CAN1 on PD1 (TX) / PD0 (RX), alternate function 9.
    let can_tx = gpiod.pd1.into_alternate::<9>();
    let can_rx = gpiod.pd0.into_alternate::<9>();
    let hal_can = dp.CAN1.can((can_tx, can_rx), &mut rcc);

    // Bit timing for 500 kbit/s with a 16 MHz clock:
    // prescaler 2 -> tq = 125 ns; 16 tq per bit = 1 (sync) + 13 (BS1) + 2 (BS2)
    // -> 2 us per bit = 500 kbit/s, sample point at 14/16 = 87.5 %.
    // BTR: SJW = 0 (1 tq), TS2 = 1 (BS2 - 1), TS1 = 12 (BS1 - 1), BRP = 1 (prescaler - 1).
    const BTR_500K: u32 = (1 << 20) | (12 << 16) | 1;

    let mut can = bxcan::Can::builder(hal_can)
        .set_bit_timing(BTR_500K)
        .enable();

    // Hardware filter: accept only data frames with standard id 0x100.
    // Extended frames never match a standard-id filter.
    {
        let mut filter = Mask32::frames_with_std_id(
            StandardId::new(RX_ID).unwrap(),
            StandardId::new(0x7FF).unwrap(),
        );
        filter.data_frames_only();
        let mut filters = can.modify_filters();
        filters.clear();
        filters.enable_bank(0, Fifo::Fifo0, filter);
    }

    put!(tx, b"ready\r\n");

    loop {
        // Overrun and empty-FIFO conditions are both skipped.
        let frame = match can.receive() {
            Ok(frame) => frame,
            Err(_) => continue,
        };

        // Software double-check: standard id 0x100, data frame only.
        let is_request = matches!(frame.id(), Id::Standard(id) if id.as_raw() == RX_ID)
            && frame.is_data_frame();
        if !is_request {
            continue;
        }
        let Some(data) = frame.data() else {
            continue;
        };

        // Reverse the payload.
        let len = data.len();
        let mut buf = [0u8; 8];
        for i in 0..len {
            buf[i] = data[len - 1 - i];
        }
        let Some(payload) = Data::new(&buf[..len]) else {
            continue;
        };

        let reply = Frame::new_data(StandardId::new(TX_ID).unwrap(), payload);
        let _ = nb::block!(can.transmit(&reply));
    }
}
