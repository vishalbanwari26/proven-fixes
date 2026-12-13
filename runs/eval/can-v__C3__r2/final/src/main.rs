//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2 TX / PA3 RX) at 115200 baud, prints `ready\r\n` once set up.
//! - CAN1 (PD0 RX / PD1 TX) at 500 kbit/s.
//! - A standard data frame with id 0x300 is answered with a frame with id 0x301
//!   carrying `[number of data bytes, sum of data bytes mod 256]`.
//! - Every other frame (including extended ids) is ignored.
//!
//! Received frames are drained from CAN1 FIFO0 in an interrupt handler into a
//! small queue, so back-to-back frames are not lost while a response is sent.

#![no_main]
#![no_std]

use core::cell::RefCell;

use bxcan::{filter::Mask32, Data, Fifo, Frame, Id, StandardId};
use cortex_m::interrupt::{self as ci, Mutex};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{
    can::{Can1, CanExt},
    interrupt, pac,
    prelude::*,
    rcc::Config,
    serial::Serial,
};

const REQUEST_ID: u16 = 0x300;
const RESPONSE_ID: u16 = 0x301;
const QLEN: usize = 16;

/// Fixed-size ring buffer of (byte count, byte sum) pairs awaiting a response.
struct Queue {
    buf: [(u8, u8); QLEN],
    head: usize,
    len: usize,
}

impl Queue {
    const fn new() -> Self {
        Queue {
            buf: [(0, 0); QLEN],
            head: 0,
            len: 0,
        }
    }

    fn push(&mut self, v: (u8, u8)) {
        if self.len < QLEN {
            self.buf[(self.head + self.len) % QLEN] = v;
            self.len += 1;
        }
    }

    fn pop(&mut self) -> Option<(u8, u8)> {
        if self.len == 0 {
            return None;
        }
        let v = self.buf[self.head];
        self.head = (self.head + 1) % QLEN;
        self.len -= 1;
        Some(v)
    }
}

static CAN: Mutex<RefCell<Option<bxcan::Can<Can1>>>> = Mutex::new(RefCell::new(None));
static QUEUE: Mutex<RefCell<Queue>> = Mutex::new(RefCell::new(Queue::new()));

#[interrupt]
fn CAN1_RX0() {
    ci::free(|cs| {
        let mut slot = CAN.borrow(cs).borrow_mut();
        let Some(can) = slot.as_mut() else {
            return;
        };
        let mut queue = QUEUE.borrow(cs).borrow_mut();
        loop {
            match can.receive() {
                Ok(frame) => {
                    // Only standard-id data frames with id 0x300 are of interest.
                    if let Id::Standard(id) = frame.id() {
                        if id.as_raw() == REQUEST_ID && !frame.is_remote_frame() {
                            if let Some(data) = frame.data() {
                                let count = data.len() as u8;
                                let sum = data.iter().fold(0u8, |acc, b| acc.wrapping_add(*b));
                                queue.push((count, sum));
                            }
                        }
                    }
                }
                Err(nb::Error::WouldBlock) => break,
                // An overrun drops one frame; keep draining the FIFO.
                Err(nb::Error::Other(_)) => continue,
            }
        }
    });
}

/// Transmit a response, retrying while all transmit mailboxes are busy.
fn send_response(count: u8, sum: u8) {
    let id = StandardId::new(RESPONSE_ID).unwrap();
    let data = Data::new(&[count, sum]).unwrap();
    let frame = Frame::new_data(id, data);
    loop {
        let sent = ci::free(|cs| {
            let mut slot = CAN.borrow(cs).borrow_mut();
            slot.as_mut().unwrap().transmit(&frame).is_ok()
        });
        if sent {
            break;
        }
    }
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp
        .RCC
        .freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2: PA2 (TX) / PA3 (RX) at 115200 baud.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _) = serial.split();

    // CAN1: PD1 (TX) / PD0 (RX), alternate function 9.
    let can_tx = gpiod.pd1.into_alternate::<9>();
    let can_rx = gpiod.pd0.into_alternate::<9>();
    let hal_can = dp.CAN1.can((can_tx, can_rx), &mut rcc);

    // 500 kbit/s from 16 MHz APB1: prescaler 2, 16 time quanta per bit.
    let mut can = bxcan::Can::builder(hal_can)
        .set_bit_timing(0x001C_0001)
        .enable();

    // Accept everything into FIFO0; software filters on id and frame type.
    can.modify_filters()
        .enable_bank(0, Fifo::Fifo0, Mask32::accept_all());
    can.enable_interrupt(bxcan::Interrupt::Fifo0MessagePending);

    ci::free(|cs| {
        let _ = CAN.borrow(cs).replace(Some(can));
    });
    unsafe { cortex_m::peripheral::NVIC::unmask(pac::Interrupt::CAN1_RX0) };

    for &byte in b"ready\r\n" {
        let _ = nb::block!(tx.write(byte));
    }

    loop {
        if let Some((count, sum)) = ci::free(|cs| QUEUE.borrow(cs).borrow_mut().pop()) {
            send_response(count, sum);
        }
    }
}
