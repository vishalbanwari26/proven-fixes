//! Button B1 (PA0) toggles LD6 (PD15, blue) on the STM32F4 Discovery.
//! Status lines go out over USART2 (PA2 TX, 115200 baud).

#![no_main]
#![no_std]

use cortex_m::peripheral::{syst::SystClkSource, Peripherals as CorePeripherals};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{pac, prelude::*, rcc::Config, serial::{Serial, Tx}};

/// Debounce window in milliseconds: a new button level must hold this long.
const DEBOUNCE_MS: u32 = 20;

/// SysClk is 16 MHz (HSI), so one SysTick period of 16_000 cycles is 1 ms.
const SYSCLK_HZ: u32 = 16_000_000;
const TICK_RELOAD: u32 = SYSCLK_HZ / 1000 - 1;

/// Blocking transmit of a complete, already-formatted line.
fn print(tx: &mut Tx<pac::USART2>, bytes: &[u8]) {
    for &b in bytes {
        let _ = nb::block!(tx.write(b));
    }
}

#[entry]
fn main() -> ! {
    let mut cp = CorePeripherals::take().unwrap();
    let dp = pac::Peripherals::take().unwrap();

    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // Blue LED LD6 on PD15, starts off.
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();
    let mut led_on = false;

    // User button B1 on PA0, active high (pressed = 1).
    let button = gpioa.pa0.into_pull_down_input();

    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    print(&mut tx, b"ready\r\n");

    // 1 ms SysTick tick, polled through COUNTFLAG.
    cp.SYST.set_clock_source(SystClkSource::Core);
    cp.SYST.set_reload(TICK_RELOAD);
    cp.SYST.clear_current();
    cp.SYST.enable_counter();

    // Debounce state: `stable` is the accepted level, `candidate` is the
    // level currently being observed, and `hold` counts consecutive ms it has held.
    let mut stable = false;
    let mut candidate = false;
    let mut hold: u32 = 0;

    loop {
        while !cp.SYST.has_wrapped() {}

        let level = button.is_high();
        if level != candidate {
            candidate = level;
            hold = 0;
        } else if hold < DEBOUNCE_MS {
            hold += 1;
            if hold == DEBOUNCE_MS && candidate != stable {
                stable = candidate;
                // Count a press only on the low->high edge.
                if stable {
                    led_on = !led_on;
                    if led_on {
                        led.set_high();
                        print(&mut tx, b"BLUE on\r\n");
                    } else {
                        led.set_low();
                        print(&mut tx, b"BLUE off\r\n");
                    }
                }
            }
        }
    }
}
