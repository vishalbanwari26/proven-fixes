//! CAN responder on the STM32F4 Discovery.
//!
//! - USART2 on PA2/PA3 at 115200 baud prints `ready\r\n` once CAN1 is up.
//! - CAN1 on PD0 (RX) / PD1 (TX) at 500 kbit/s, receiving into FIFO 0.
//! - A data frame with standard id 0x100 is answered with standard id 0x101
//!   carrying the same bytes in reverse order. All other frames are ignored.
//!
//! CAN1 is driven through its register block (RM0090, bxCAN) so the firmware
//! needs no extra crates.

#![no_main]
#![no_std]

use core::ptr::{read_volatile, write_volatile};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{pac, prelude::*, rcc::Config, serial::Serial};

// Peripheral base addresses (STM32F407).
const RCC_APB1ENR: usize = 0x4002_3800 + 0x40;
const GPIOD: usize = 0x4002_0C00;
const GPIOD_MODER: usize = GPIOD + 0x00;
const GPIOD_AFRL: usize = GPIOD + 0x20;
const CAN1: usize = 0x4000_6400;

// bxCAN register offsets from CAN1.
const MCR: usize = 0x00;
const MSR: usize = 0x04;
const TSR: usize = 0x08;
const RF0R: usize = 0x0C;
const BTR: usize = 0x1C;
const TX_MAILBOX0: usize = 0x180; // TIR, TDTR, TDLR, TDHR; stride 0x10
const RX_FIFO0: usize = 0x1B0; // RIR, RDTR, RDLR, RDHR
const FMR: usize = 0x200;
const FM1R: usize = 0x204;
const FS1R: usize = 0x20C;
const FFA1R: usize = 0x214;
const FA1R: usize = 0x21C;
const F0R1: usize = 0x240;
const F0R2: usize = 0x244;

// 500 kbit/s from a 16 MHz APB1 clock: BRP=2 (prescaler 2), 16 time quanta
// per bit (1 sync + 13 TS1 + 2 TS2), SJW=1. BTR = SJW<<24 | TS2<<20 | TS1<<16 | BRP.
const BTR_500K: u32 = (0 << 24) | (1 << 20) | (12 << 16) | 1;

const RX_ID: u32 = 0x100;
const TX_ID: u32 = 0x101;

#[inline(always)]
fn rd(addr: usize) -> u32 {
    // SAFETY: `addr` is a valid memory-mapped register address on this MCU.
    unsafe { read_volatile(addr as *const u32) }
}

#[inline(always)]
fn wr(addr: usize, val: u32) {
    // SAFETY: `addr` is a valid memory-mapped register address on this MCU.
    unsafe { write_volatile(addr as *mut u32, val) }
}

#[inline(always)]
fn modify(addr: usize, f: impl FnOnce(u32) -> u32) {
    wr(addr, f(rd(addr)));
}

/// Queue a standard-id data frame on the first free transmit mailbox.
fn send(id: u32, bytes: &[u8]) {
    let mbox = loop {
        let tsr = rd(CAN1 + TSR);
        if let Some(m) = (0..3usize).find(|&m| tsr & (1 << (26 + m)) != 0) {
            break m;
        }
    };

    let mut lo = 0u32;
    let mut hi = 0u32;
    for (i, &b) in bytes.iter().enumerate() {
        if i < 4 {
            lo |= (b as u32) << (8 * i);
        } else {
            hi |= (b as u32) << (8 * (i - 4));
        }
    }

    let base = CAN1 + TX_MAILBOX0 + mbox * 0x10;
    wr(base + 0x04, bytes.len() as u32 & 0xF); // TDTR: DLC
    wr(base + 0x08, lo); // TDLR
    wr(base + 0x0C, hi); // TDHR
    wr(base, (id << 21) | 1); // TIR: standard id, TXRQ
}

#[entry]
fn main() -> ! {
    let dp = pac::Peripherals::take().unwrap();
    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    // Splitting GPIOD enables its clock; pins are configured below.
    let _ = dp.GPIOD.split(&mut rcc);

    let tx = gpioa.pa2;
    let rx = gpioa.pa3;

    let serial = Serial::new(
        dp.USART2,
        (tx, rx),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();

    let (mut utx, _) = serial.split();

    // PD0 = CAN1_RX, PD1 = CAN1_TX, both alternate function AF9.
    modify(GPIOD_MODER, |v| (v & !0xF) | 0xA);
    modify(GPIOD_AFRL, |v| (v & !0xFF) | 0x99);

    // CAN1 bus clock.
    modify(RCC_APB1ENR, |v| v | (1 << 25));

    // Leave sleep mode and request initialisation.
    modify(CAN1 + MCR, |v| (v & !(1 << 1)) | 1);
    while rd(CAN1 + MSR) & 1 == 0 {}

    wr(CAN1 + BTR, BTR_500K);
    // Automatic bus-off recovery.
    modify(CAN1 + MCR, |v| v | (1 << 6));

    // Filter bank 0: 32-bit mask mode, FIFO 0, mask 0 / id 0 accepts every frame.
    // Software does the id check so that extended-id frames are dropped there.
    modify(FMR, |v| v | 1); // FINIT
    modify(FM1R, |v| v & !1);
    modify(FS1R, |v| v | 1);
    modify(FFA1R, |v| v & !1);
    wr(F0R1, 0);
    wr(F0R2, 0);
    modify(FA1R, |v| v | 1);
    modify(FMR, |v| v & !1);

    // Leave initialisation mode and wait for the bus interface to sync.
    modify(CAN1 + MCR, |v| v & !1);
    while rd(CAN1 + MSR) & 1 != 0 {}

    for &b in b"ready\r\n" {
        let _ = nb::block!(utx.write(b));
    }

    loop {
        if rd(CAN1 + RF0R) & 0x3 == 0 {
            continue;
        }

        let rir = rd(RX_FIFO0);
        let rdtr = rd(RX_FIFO0 + 0x04);
        let rdlr = rd(RX_FIFO0 + 0x08);
        let rdhr = rd(RX_FIFO0 + 0x0C);

        // Release the FIFO 0 slot (RFOM0). Write only this bit so the
        // rc_w1 status flags in RF0R are not cleared by accident.
        wr(CAN1 + RF0R, 1 << 5);

        let extended = rir & (1 << 2) != 0;
        let remote = rir & (1 << 1) != 0;
        let std_id = rir >> 21;
        if extended || remote || std_id != RX_ID {
            continue;
        }

        let len = ((rdtr & 0xF) as usize).min(8);
        let mut data = [0u8; 8];
        for i in 0..4 {
            data[i] = (rdlr >> (8 * i)) as u8;
            data[4 + i] = (rdhr >> (8 * i)) as u8;
        }

        let mut reply = [0u8; 8];
        for i in 0..len {
            reply[i] = data[len - 1 - i];
        }

        send(TX_ID, &reply[..len]);
    }
}
