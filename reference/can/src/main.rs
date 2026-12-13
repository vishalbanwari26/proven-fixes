//! Reference: answer CAN frames with standard id 0x100 on id 0x101, bytes reversed.
#![no_main]
#![no_std]

use bxcan::filter::Mask32;
use bxcan::{Data, Fifo, Frame, Id, StandardId};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    pac,
    prelude::*,
    rcc::Config,
    serial::{Serial, Tx},
};

fn send(tx: &mut Tx<pac::USART2>, text: &[u8]) {
    for &byte in text {
        let _ = nb::block!(tx.write(byte));
    }
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    // PCLK1 16 MHz, 500 kbit/s: prescaler 2, BS1 13 tq, BS2 2 tq.
    let mut can = bxcan::Can::builder(dp.CAN1.can((gpiod.pd1, gpiod.pd0), &mut rcc))
        .set_bit_timing(0x001c_0001)
        .enable();
    can.modify_filters()
        .enable_bank(0, Fifo::Fifo0, Mask32::accept_all());

    send(&mut tx, b"ready\r\n");
    let request = StandardId::new(0x100).unwrap();
    let answer = StandardId::new(0x101).unwrap();
    loop {
        if let Ok(frame) = can.receive() {
            if frame.id() != Id::Standard(request) {
                continue;
            }
            if let Some(data) = frame.data() {
                let mut reversed = [0u8; 8];
                let len = data.len();
                for (i, &b) in data.iter().enumerate() {
                    reversed[len - 1 - i] = b;
                }
                let reply = Frame::new_data(answer, Data::new(&reversed[..len]).unwrap());
                let _ = nb::block!(can.transmit(&reply));
            }
        }
    }
}
