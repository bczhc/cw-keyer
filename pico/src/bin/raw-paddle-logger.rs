#![no_std]
#![no_main]

use defmt::{panic, unwrap};
use embassy_executor::Spawner;
use embassy_futures::join::join;
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::peripherals::USB;
use embassy_rp::pwm::Pwm;
use embassy_rp::usb::{Driver, Instance, InterruptHandler};
use embassy_rp::{bind_interrupts, pwm};
use embassy_time::Timer;
use embassy_usb::class::cdc_acm::{CdcAcmClass, State};
use embassy_usb::driver::EndpointError;
use embassy_usb::{Builder, Config};
use keyer_lib::debouncer::Action;
use keyer_lib::keyer::{KeyEvent, Keyer, KeyerMode};
use keyer_pico::{current_micro, current_nano, PaddleDebouncer};
use log::{info, log};
use {defmt_rtt as _, panic_probe as _};

bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => InterruptHandler<USB>;
});

const WPM: f64 = 25.0;
const KEYER_MODE: KeyerMode = KeyerMode::Ultimatic;

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    let driver = Driver::new(p.USB, Irqs);
    spawner.spawn(unwrap!(logger_task(driver)));

    let mut led = Output::new(p.PIN_25, Level::Low);
    // The final key output. Active-low.
    // let mut key_out = Output::new(p.PIN_4, Level::High);
    let dit_pin = Input::new(p.PIN_3, Pull::Up);
    let dah_pin = Input::new(p.PIN_4, Pull::Up);

    let mut prev_dit = false;
    let mut prev_dah = false;

    loop {
        let dit = dit_pin.is_low();
        if dit != prev_dit {
            prev_dit = dit;
            if dit {
                info!("dit down")
            } else {
                info!("dit up");
            }
        }

        let dah = dah_pin.is_low();
        if dah != prev_dah {
            prev_dah = dah;
            if dah {
                info!("dah down")
            } else {
                info!("dah up");
            }
        }


        Timer::after_secs(0).await;
    }
}

#[embassy_executor::task]
async fn logger_task(driver: Driver<'static, USB>) {
    embassy_usb_logger::run!(1024, log::LevelFilter::Info, driver);
}
