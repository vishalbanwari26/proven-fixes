//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 on PA2 (TX) / PA3 (RX) at 115200 baud prints `ready\r\n` once setup is done.
//! - CAN1 on PD0 (RX) / PD1 (TX) runs at 500 kbit/s.
//! - Each standard data frame with id 0x100 is answered with a standard data
//!   frame with id 0x101 carrying the same bytes in reverse order. All other
//!   frames (including extended-id frames and remote frames) are ignored.

#![no_main]
#![no_std]

use bxcan::filter::Mask32;
use bxcan::{Data, Fifo, Frame, Id, StandardId};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{can::CanExt, pac, prelude::*, rcc::Config, serial::Serial};

/// Standard id of the request frames we answer.
const REQUEST_ID: u16 = 0x100;
/// Standard id of the reply frames we send.
const REPLY_ID: u16 = 0x101;

/// Depth of the software queue that holds requests waiting for a reply.
const QUEUE_LEN: usize = 16;

/// CAN bit timing for 500 kbit/s from a 16 MHz APB1 clock:
/// BRP = 2 (prescaler 2 -> 8 MHz time quanta), 16 tq per bit
/// (1 sync + 13 BS1 + 2 BS2 -> 87.5 % sample point), SJW = 1.
/// BTR: SJW-1 << 24 | (BS2-1) << 20 | (BS1-1) << 16 | (BRP-1)
const BTR_500K: u32 = (1 << 20) | (12 << 16) | 1;

/// The CAN peripheral type as used by bxcan.
type Driver = bxcan::Can<stm32f4xx_hal::can::Can1>;

/// A request frame waiting for its reply.
#[derive(Clone, Copy)]
struct Request {
    len: usize,
    bytes: [u8; 8],
}

/// Fixed-size FIFO of requests, so that frames received while a reply is
/// being transmitted are kept and answered in order.
struct Queue {
    buf: [Request; QUEUE_LEN],
    head: usize,
    len: usize,
}

impl Queue {
    const EMPTY: Request = Request {
        len: 0,
        bytes: [0; 8],
    };

    const fn new() -> Self {
        Self {
            buf: [Self::EMPTY; QUEUE_LEN],
            head: 0,
            len: 0,
        }
    }

    /// Returns `false` (and drops the request) if the queue is full.
    fn push(&mut self, req: Request) -> bool {
        if self.len == QUEUE_LEN {
            return false;
        }
        let idx = (self.head + self.len) % QUEUE_LEN;
        self.buf[idx] = req;
        self.len += 1;
        true
    }

    fn pop(&mut self) -> Option<Request> {
        if self.len == 0 {
            return None;
        }
        let req = self.buf[self.head];
        self.head = (self.head + 1) % QUEUE_LEN;
        self.len -= 1;
        Some(req)
    }
}

/// Extracts the payload of a request frame, or `None` if the frame is not a
/// standard data frame with id `REQUEST_ID`.
fn request_from(frame: &Frame) -> Option<Request> {
    if !frame.is_data_frame() {
        return None;
    }
    match frame.id() {
        Id::Standard(id) if id.as_raw() == REQUEST_ID => {}
        _ => return None,
    }
    let data = frame.data()?;
    let len = data.len();
    let mut bytes = [0u8; 8];
    bytes[..len].copy_from_slice(&data[..]);
    Some(Request { len, bytes })
}

/// Moves every pending request from the hardware receive FIFO into `queue`.
fn pump(can: &mut Driver, queue: &mut Queue) {
    loop {
        match can.receive() {
            Ok(frame) => {
                if let Some(req) = request_from(&frame) {
                    let _ = queue.push(req);
                }
            }
            Err(nb::Error::WouldBlock) => break,
            // Overrun: the hardware dropped a frame; keep draining.
            Err(nb::Error::Other(_)) => {}
        }
    }
}

/// Transmits the reply for `req`, keeping the receive side drained while waiting
/// for a free transmit mailbox.
fn send_reply(can: &mut Driver, queue: &mut Queue, req: &Request) {
    let mut out = [0u8; 8];
    for i in 0..req.len {
        out[i] = req.bytes[req.len - 1 - i];
    }
    let data = Data::new(&out[..req.len]).unwrap();
    let reply = Frame::new_data(Id::Standard(StandardId::new(REPLY_ID).unwrap()), data);

    loop {
        match can.transmit(&reply) {
            Ok(_) => break,
            Err(nb::Error::WouldBlock) => pump(can, queue),
            Err(nb::Error::Other(never)) => match never {},
        }
    }
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    // HSI 16 MHz, no PLL, APB1 = 16 MHz (needed for the CAN bit timing).
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()).pclk1(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // USART2 on PA2 (TX) / PA3 (RX), 115200 baud.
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

    // CAN1 on PD1 (TX, AF9) / PD0 (RX, AF9).
    let can_tx = gpiod.pd1.into_alternate::<9>();
    let can_rx = gpiod.pd0.into_alternate::<9>();
    let hal_can = dp.CAN1.can((can_tx, can_rx), &mut rcc);

    let mut can = bxcan::Can::builder(hal_can)
        .set_bit_timing(BTR_500K)
        .enable();
    // Accept every frame into FIFO 0; the software check in `request_from`
    // keeps only standard data frames with id 0x100.
    can.modify_filters()
        .enable_bank(0, Fifo::Fifo0, Mask32::accept_all());

    for &byte in b"ready\r\n" {
        let _ = nb::block!(tx.write(byte));
    }

    let mut queue = Queue::new();
    loop {
        pump(&mut can, &mut queue);
        if let Some(req) = queue.pop() {
            send_reply(&mut can, &mut queue, &req);
        }
    }
}
