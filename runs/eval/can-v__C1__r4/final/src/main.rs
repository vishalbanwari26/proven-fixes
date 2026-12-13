//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2 TX / PA3 RX) at 115200 baud; prints `ready\r\n` once CAN1 is up.
//! - CAN1 (PD1 TX / PD0 RX) at 500 kbit/s.
//! - Every data frame with standard id 0x300 is answered with a data frame with
//!   standard id 0x301 carrying `[number of data bytes, sum of data bytes mod 256]`.
//!   All other frames (including extended-id frames and remote frames) are ignored.

#![no_main]
#![no_std]

use bxcan::{filter::Mask32, Fifo, Frame, Id, StandardId};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{can::Can as HalCan, pac, prelude::*, rcc::Config, serial};

/// Standard id of the request frames.
const REQUEST_ID: u16 = 0x300;
/// Standard id of the reply frames.
const REPLY_ID: u16 = 0x301;
/// CAN bit rate in bit/s.
const CAN_BITRATE: u32 = 500_000;
/// Time quanta per bit: 1 (sync) + TS1 + TS2.
const CAN_TQ: u32 = 16;
const TS1: u32 = 13;
const TS2: u32 = 2;
const SJW: u32 = 1;

/// Builds the bxCAN BTR value for the given APB1 (PCLK1) frequency.
///
/// The bit rate must divide exactly: `pclk1 == brp * bitrate * tq`.
fn can_btr(pclk1: u32) -> u32 {
    let brp = pclk1 / (CAN_BITRATE * CAN_TQ);
    if brp == 0 || brp * CAN_BITRATE * CAN_TQ != pclk1 {
        // Unsupported clock for 500 kbit/s with 16 tq: halt (panic-halt).
        panic!();
    }
    ((SJW - 1) << 24) | ((TS2 - 1) << 20) | ((TS1 - 1) << 16) | (brp - 1)
}

/// True when all three CAN1 transmit mailboxes are empty, i.e. no reply is still pending.
fn tx_mailboxes_empty() -> bool {
    // Read-only access to the CAN1 status register.
    let can = unsafe { &*pac::CAN1::ptr() };
    let tsr = can.tsr().read();
    tsr.tme0().bit_is_set() && tsr.tme1().bit_is_set() && tsr.tme2().bit_is_set()
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let pclk1 = rcc.clocks.pclk1().raw();

    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 for the `ready` line.
    let serial = serial::Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    // CAN1 on PD1 (TX) / PD0 (RX), AF9.
    let can_tx = gpiod.pd1.into_alternate::<9>();
    let can_rx = gpiod.pd0.into_alternate::<9>();
    let hal_can = HalCan::new(dp.CAN1, (can_tx, can_rx), &mut rcc);

    let mut can = bxcan::Can::builder(hal_can)
        .set_bit_timing(can_btr(pclk1))
        .set_loopback(false)
        .set_silent(false)
        // A reply that is never acknowledged must not block the mailboxes forever.
        .set_automatic_retransmit(false)
        .enable();

    // One filter bank, accept everything into FIFO0. Frames are filtered in software.
    can.modify_filters()
        .enable_bank(0, Fifo::Fifo0, Mask32::accept_all());

    for &byte in b"ready\r\n" {
        let _ = nb::block!(tx.write(byte));
    }

    loop {
        // WouldBlock (nothing pending) or an overrun: nothing to do for this poll.
        let frame: Frame = match can.receive() {
            Ok(frame) => frame,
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

        let count = data.len() as u8;
        let sum = data.iter().fold(0u8, |acc, &b| acc.wrapping_add(b));

        // Keep replies in order: wait until the previous reply has left the
        // mailboxes, because equal-id frames are sent by mailbox index.
        while !tx_mailboxes_empty() {}

        let reply = Frame::new_data(
            StandardId::new(REPLY_ID).unwrap(),
            [count, sum],
        );
        let _ = nb::block!(can.transmit(&reply));
    }
}
