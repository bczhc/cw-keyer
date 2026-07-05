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
    info!("Hello there!");

    let p = embassy_rp::init(Default::default());

    let driver = Driver::new(p.USB, Irqs);
    spawner.spawn(unwrap!(logger_task(driver)));

    let mut led = Output::new(p.PIN_25, Level::Low);
    // The final key output. Active-low.
    let mut key_out = Output::new(p.PIN_4, Level::High);
    let dit_pin = Input::new(p.PIN_2, Pull::Up);
    let dah_pin = Input::new(p.PIN_3, Pull::Up);

    let mut pwm_config = pwm::Config::default();
    pwm_config.top = 22321;
    pwm_config.divider = 8.into();
    // pwm_config.compare_a = 200;
    pwm_config.compare_a = pwm_config.top / 2;
    pwm_config.enable = true;
    let mut buzzer_pwm = Pwm::new_output_a(p.PWM_SLICE7, p.PIN_14, pwm_config.clone());
    pwm_config.enable = false;
    buzzer_pwm.set_config(&pwm_config);

    let mut dit_deb = PaddleDebouncer::new(dit_pin);
    let mut dah_deb = PaddleDebouncer::new(dah_pin);

    let mut keyer = Keyer::new(WPM, KEYER_MODE);

    loop {
        let dit_emit = dit_deb.tick();
        let dah_emit = dah_deb.tick();

        let now = current_micro();
        if let Some(e) = dit_emit {
            match e {
                Action::Down => {
                    info!("dit down");
                    keyer.set_dit(true, now);
                }
                Action::Up => {
                    info!("dit up");
                    keyer.set_dit(false, now);
                }
            };
        };
        if let Some(e) = dah_emit {
            match e {
                Action::Down => {
                    info!("dah down");
                    keyer.set_dah(true, now);
                }
                Action::Up => {
                    info!("dah up");
                    keyer.set_dah(false, now);
                }
            };
        };

        let events = keyer.tick(now);

        for x in events {
            info!("{}", x.as_str());

            match x {
                KeyEvent::KeyOn => {
                    led.set_high();
                    key_out.set_low();
                    pwm_config.enable = true;
                    buzzer_pwm.set_config(&pwm_config);
                }
                KeyEvent::KeyOff => {
                    led.set_low();
                    key_out.set_high();
                    pwm_config.enable = false;
                    buzzer_pwm.set_config(&pwm_config);
                }
                _ => {}
            }
        }

        // let key_on = keyer.is_key_on();
        // if key_on != last_key_out {
        //     last_key_out = key_on;
        //     match key_on {
        //         true => info!("key on"),
        //         false => info!("key off"),
        //     };
        // }

        Timer::after_secs(0).await;
    }
}

#[embassy_executor::task]
async fn logger_task(driver: Driver<'static, USB>) {
    embassy_usb_logger::run!(1024, log::LevelFilter::Info, driver);
}
