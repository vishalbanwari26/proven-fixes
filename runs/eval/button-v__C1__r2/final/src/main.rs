//! Button B1 (PA0) toggles the blue LED LD6 (PD15) on the STM32F4 Discovery.
//! Status lines go out over USART2 (PA2 TX / PA3 RX) at 115200 baud.

#![no_main]
#![no_std]

use cortex_m::peripheral::{Peripherals as CorePeripherals, syst::SystClkSource};
use cortex_m_rt::entry;
use panic_halt as _;
use stm32f4xx_hal::{pac, prelude::*, rcc::Config, serial::Serial};

/// Number of consecutive 1 ms samples a new button level must hold before it is accepted.
const DEBOUNCE_MS: u8 = 20;

/// Write a string to the USART, one byte at a time, blocking until each byte is queued.
macro_rules! put_str {
    ($tx:expr, $s:expr) => {
        for b in $s.bytes() {
            let _ = nb::block!($tx.write(b));
        }
    };
}

#[entry]
fn main() -> ! {
    let cp = CorePeripherals::take().unwrap();
    let dp = pac::Peripherals::take().unwrap();

    let mut rcc = dp.RCC.freeze(Config::hsi().sysclk(16.MHz()));
    let hclk_hz: u32 = rcc.clocks.hclk().to_Hz();

    let gpioa = dp.GPIOA.split(&mut rcc);
    let gpiod = dp.GPIOD.split(&mut rcc);

    // B1 is active high: pressed drives PA0 high.
    let button = gpioa.pa0.into_pull_down_input();

    // LD6 (blue) is PD15, active high. It starts off.
    let mut led = gpiod.pd15.into_push_pull_output();
    led.set_low();

    let serial = Serial::new(
        dp.USART2,
        (gpioa.pa2, gpioa.pa3),
        stm32f4xx_hal::serial::Config::default().baudrate(115_200.bps()),
        &mut rcc,
    )
    .unwrap();
    let (mut tx, _rx) = serial.split();

    // SysTick gives a 1 ms sample tick, used only for debouncing.
    let mut syst = cp.SYST;
    syst.set_clock_source(SystClkSource::Core);
    syst.set_reload(hclk_hz / 1000 - 1);
    syst.clear_current();
    syst.enable_counter();

    // Accept the level present at reset as the starting state, so a button
    // already held at power-up does not count as a click.
    let mut stable = button.is_high();
    let mut candidate = stable;
    let mut count: u8 = 0;

    put_str!(tx, "ready\r\n");

    loop {
        while !syst.has_wrapped() {}

        let level = button.is_high();
        if level == candidate {
            if count < DEBOUNCE_MS {
                count += 1;
            }
        } else {
            candidate = level;
            count = 0;
        }

        // A new level has been stable for DEBOUNCE_MS: accept it.
        // Only a press (low -> high) toggles the LED. A release is accepted silently.
        if count >= DEBOUNCE_MS && candidate != stable {
            stable = candidate;
            if stable {
                led.toggle();
                if led.is_set_high() {
                    put_str!(tx, "BLUE on\r\n");
                } else {
                    put_str!(tx, "BLUE off\r\n");
                }
            }
        }
    }
}
