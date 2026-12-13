//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 (PA2 TX / PA3 RX) at 115200 baud, used for the `ready` banner.
//! - CAN1 (PD1 TX / PD0 RX) at 500 kbit/s.
//! - Every data frame with standard id 0x100 (1..=8 bytes) is answered with a
//!   data frame with standard id 0x101 carrying the payload reversed.
//!   Everything else (other ids, extended ids, remote frames) is ignored.

#![no_main]
#![no_std]

use bxcan::filter::Mask32;
use bxcan::{Data, Fifo, Frame, Id, StandardId};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{pac, prelude::*, rcc::Config, serial::Serial};

/// Standard identifier of the request frames we answer.
const REQUEST_ID: u16 = 0x100;
/// Standard identifier of the reply frames we send.
const REPLY_ID: u16 = 0x101;

/// Bit timing for 500 kbit/s with APB1 = 16 MHz:
/// BRP = 2 (divide by 2), 16 time quanta per bit
/// (1 sync + 13 BS1 + 2 BS2), sample point 87.5 %, SJW = 1.
/// Register layout: TS2 in bits 22:20 (value 1 -> 2 tq),
/// TS1 in bits 19:16 (value 12 -> 13 tq), BRP in bits 9:0 (value 1 -> /2).
const BTR_500K: u32 = (1 << 20) | (12 << 16) | 1;

/// Number of replies we can hold while the transmitter is busy.
const QUEUE_LEN: usize = 32;

/// Newtype that lets the bxcan driver own the CAN1 register block.
///
/// `bxcan` cannot be implemented directly on `pac::CAN1` from this crate
/// (both the trait and the type are foreign), so we wrap it.
struct Can1(pac::CAN1);

// Safety: `REGISTERS` points at the CAN1 register block, which is owned by
// this wrapper for the lifetime of the driver.
unsafe impl bxcan::Instance for Can1 {
    const REGISTERS: *mut bxcan::RegisterBlock = pac::CAN1::ptr() as *mut _;
}

// Safety: CAN1 is the master instance and owns the shared filter bank set
// (28 banks on STM32F4).
unsafe impl bxcan::FilterOwner for Can1 {
    const NUM_FILTER_BANKS: u8 = 28;
}

// Safety: CAN1 is the master of the filter configuration.
unsafe impl bxcan::MasterInstance for Can1 {}

/// Small FIFO of pending reply payloads, sent strictly in arrival order.
struct ReplyQueue {
    buf: [Data; QUEUE_LEN],
    head: usize,
    len: usize,
}

impl ReplyQueue {
    const fn new() -> Self {
        Self {
            buf: [Data::empty(); QUEUE_LEN],
            head: 0,
            len: 0,
        }
    }

    /// Appends a reply. Returns `false` if the queue is full (reply dropped).
    fn push(&mut self, data: Data) -> bool {
        if self.len == QUEUE_LEN {
            return false;
        }
        let idx = (self.head + self.len) % QUEUE_LEN;
        self.buf[idx] = data;
        self.len += 1;
        true
    }

    fn front(&self) -> Option<Data> {
        if self.len == 0 {
            None
        } else {
            Some(self.buf[self.head])
        }
    }

    fn pop(&mut self) {
        if self.len > 0 {
            self.head = (self.head + 1) % QUEUE_LEN;
            self.len -= 1;
        }
    }
}

/// Builds the reply payload for a received frame, or `None` if the frame
/// must be ignored.
fn reply_for(frame: &Frame) -> Option<Data> {
    // Only standard-id data frames with id 0x100 are requests.
    if frame.is_remote_frame() {
        return None;
    }
    match frame.id() {
        Id::Standard(id) if id.as_raw() == REQUEST_ID => {}
        _ => return None,
    }
    let payload: &[u8] = frame.data()?;
    let n = payload.len();
    if n == 0 || n > 8 {
        return None;
    }
    let mut reversed = [0u8; 8];
    for (dst, src) in reversed.iter_mut().zip(payload.iter().rev()) {
        *dst = *src;
    }
    Data::new(&reversed[..n])
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // Enable the CAN1 bus clock (APB1ENR.CAN1EN). The HAL's Rcc does not
    // expose the pac RCC, so this is done with a direct register write.
    // SAFETY: plain read-modify-write of RCC_APB1ENR; no other code touches it.
    unsafe {
        (*pac::RCC::ptr())
            .apb1enr()
            .modify(|_, w| w.can1en().set_bit());
    }

    // USART2 on PA2 (TX) / PA3 (RX) at 115200 baud.
    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _) = serial.split();

    // CAN1 pins: PD1 = TX, PD0 = RX, both alternate function 9.
    // The pins must stay alive so their AF configuration is kept.
    let _can_tx = gpiod.pd1.into_alternate::<9>();
    let _can_rx = gpiod.pd0.into_alternate::<9>();

    // Bring up CAN1 at 500 kbit/s. `enable()` leaves init mode and waits
    // for 11 recessive bits on the bus to sync.
    let mut can = bxcan::Can::builder(Can1(dp.CAN1))
        .set_bit_timing(BTR_500K)
        .enable();

    // Hardware filter: accept only standard data frames with id 0x100.
    // Extended frames are rejected by the IDE bit in the mask. The software
    // check in `reply_for` repeats this for safety.
    {
        let request_id = StandardId::new(REQUEST_ID).unwrap();
        let all_bits = StandardId::new(0x7FF).unwrap();
        let mut mask = Mask32::frames_with_std_id(request_id, all_bits);
        mask.data_frames_only();
        can.modify_filters().enable_bank(0, Fifo::Fifo0, mask);
    }

    // Ready banner, sent once everything is configured.
    for &byte in b"ready\r\n" {
        let _ = nb::block!(tx.write(byte));
    }

    let reply_id = StandardId::new(REPLY_ID).unwrap();
    let mut queue = ReplyQueue::new();

    loop {
        // Drain every frame waiting in the receive FIFOs.
        loop {
            match can.receive() {
                Ok(frame) => {
                    if let Some(data) = reply_for(&frame) {
                        // Queue full: the reply is dropped (cannot happen in
                        // practice; the queue is much deeper than the bus burst).
                        let _ = queue.push(data);
                    }
                }
                Err(nb::Error::WouldBlock) => break,
                // Overrun: a frame was lost by the hardware; keep draining.
                Err(nb::Error::Other(_)) => {}
            }
        }

        // Send the oldest pending reply only when no mailbox is busy, so
        // replies leave the node in the order their requests arrived.
        if can.is_transmitter_idle() {
            if let Some(data) = queue.front() {
                let reply = Frame::new_data(reply_id, data);
                match can.transmit(&reply) {
                    Ok(_) => queue.pop(),
                    Err(nb::Error::WouldBlock) => {}
                    Err(nb::Error::Other(never)) => match never {},
                }
            }
        }
    }
}
