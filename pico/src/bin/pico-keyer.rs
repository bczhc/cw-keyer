#![no_std]
#![no_main]

use core::sync::atomic::{AtomicBool, Ordering};
use defmt::{panic, unwrap};
use embassy_executor::Spawner;
use embassy_futures::join::join;
use embassy_futures::select::select;
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::peripherals::USB;
use embassy_rp::pwm::Pwm;
use embassy_rp::usb::{Driver, Instance, InterruptHandler};
use embassy_rp::{bind_interrupts, pwm};
use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::signal::Signal;
use embassy_time::Timer;
use embassy_usb::class::cdc_acm::{CdcAcmClass, State};
use embassy_usb::driver::EndpointError;
use embassy_usb::{Builder, Config};
use keyer_lib::debouncer::Action;
use keyer_lib::keyer::{KeyEvent, Keyer, KeyerMode};
use keyer_lib::player;
use keyer_lib::player::Player;
use keyer_pico::{current_micro, current_nano, PaddleDebouncer};
use log::{info, log};
use {defmt_rtt as _, panic_probe as _};

bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => InterruptHandler<USB>;
});

const WPM: f64 = 25.0;
const KEYER_MODE: KeyerMode = KeyerMode::Ultimatic;
static LED_STATE: Signal<ThreadModeRawMutex, bool> = Signal::new();
static KEY_STATE: Signal<ThreadModeRawMutex, bool> = Signal::new();

struct KeyOut {
    pwm_buzzer: Pwm<'static>,
    pwm_config: pwm::Config,
    pin_out: Output<'static>,
}

impl KeyOut {
    #[inline(always)]
    fn buzzer_active(&mut self, enable: bool) {
        self.pwm_config.enable = enable;
        self.pwm_buzzer.set_config(&self.pwm_config);
    }

    #[inline(always)]
    fn pin_out_active(&mut self, enable: bool) {
        self.pin_out.set_level((!enable).into() /* active-low */);
    }
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    let mut ext_button = Input::new(p.PIN_5, Pull::Up);
    let led = Output::new(p.PIN_25, Level::Low);

    let driver = Driver::new(p.USB, Irqs);
    spawner.spawn(unwrap!(logger_task(driver)));
    spawner.spawn(unwrap!(led_loop(led)));
    spawner.spawn(unwrap!(ext_button_monitor(ext_button)));

    // The final key output. Active-low.
    let mut key_pin_out = Output::new(p.PIN_4, Level::High);
    let mut dit_pin = Input::new(p.PIN_2, Pull::Up);
    let mut dah_pin = Input::new(p.PIN_3, Pull::Up);

    let mut pwm_config = pwm::Config::default();
    pwm_config.top = 22321;
    pwm_config.divider = 8.into();
    pwm_config.compare_a = pwm_config.top / 2;
    pwm_config.enable = true;
    let mut buzzer_pwm = Pwm::new_output_a(p.PWM_SLICE7, p.PIN_14, pwm_config.clone());
    pwm_config.enable = false;
    buzzer_pwm.set_config(&pwm_config);

    let key_out = KeyOut {
        pwm_buzzer: buzzer_pwm,
        pwm_config,
        pin_out: key_pin_out,
    };

    spawner.spawn(unwrap!(output_task(key_out)));

    let mut dit_deb = PaddleDebouncer::new();
    let mut dah_deb = PaddleDebouncer::new();

    let mut keyer = Keyer::new(WPM, KEYER_MODE);

    loop {
        let dit_emit = dit_deb.tick(dit_pin.is_low());
        let dah_emit = dah_deb.tick(dah_pin.is_low());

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
                    KEY_STATE.signal(true);
                }
                KeyEvent::KeyOff => {
                    KEY_STATE.signal(false);
                }
                _ => {}
            }

            // indicates the state machine enters into full idle and can sleep now
            if x == KeyEvent::WordSpace {
                select(dit_pin.wait_for_any_edge(), dah_pin.wait_for_any_edge()).await;
            }
        }

        Timer::after_secs(0).await;
    }
}

#[embassy_executor::task]
async fn ext_button_monitor(mut ext_button: Input<'static>) {
    let mut playing = false;

    loop {
        ext_button.wait_for_any_edge().await;
        let active = ext_button.is_low();
        if !playing && active {
            playing = true;

            let mut player = Player::new(25.0);
            player.set_code("-.-. --.-/-.-. --.-/-.-. --.-/-.. ./-... -.. ....- .-- -- --.-/.--. ... ./-.-");

            loop {
                let event = player.tick(current_micro());
                if let Some(e) = event {
                    match e {
                        player::KeyEvent::On => KEY_STATE.signal(true),
                        player::KeyEvent::Off => KEY_STATE.signal(false),
                    }
                }
                if player.state() == &player::State::Idle {
                    break;
                }
                Timer::after_secs(0).await;
            }
            playing = false;
        }
    }
}

#[embassy_executor::task]
async fn led_loop(mut led: Output<'static>) {
    loop {
        let level = LED_STATE.wait().await;
        led.set_level(level.into());
    }
}

#[embassy_executor::task]
async fn output_task(mut key_out: KeyOut) {
    loop {
        let key = KEY_STATE.wait().await;
        LED_STATE.signal(key);
        key_out.buzzer_active(key);
        key_out.pin_out_active(key);
    }
}

#[embassy_executor::task]
async fn logger_task(driver: Driver<'static, USB>) {
    embassy_usb_logger::run!(1024, log::LevelFilter::Info, driver);
}
