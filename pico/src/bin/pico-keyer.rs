#![feature(generic_atomic)]
#![feature(const_trait_impl)]
#![feature(const_default)]
#![no_std]
#![no_main]

use crate::display_draw::{
    draw_cw_keyer_callsign, draw_cw_keyer_info, draw_cw_keyer_title, draw_settings_screen,
};
use crate::settings::NavDirection;
use core::fmt;
use core::str::FromStr;
use core::sync::atomic::{Atomic, AtomicBool, AtomicU32, AtomicU8, Ordering};
use defmt::{panic, unwrap};
use embassy_executor::Spawner;
use embassy_futures::join::{join, join3, join4};
use embassy_futures::select::select;
use embassy_futures::yield_now;
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::i2c::{Async, I2c, InterruptHandler as I2cIH};
use embassy_rp::peripherals::{I2C1, USB};
use embassy_rp::pwm::Pwm;
use embassy_rp::usb::{Driver, Instance, InterruptHandler as UsbIH};
use embassy_rp::{bind_interrupts, i2c, pwm};
use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::mutex::Mutex;
use embassy_sync::signal::Signal;
use embassy_time::Timer;
use embassy_usb::class::cdc_acm::{CdcAcmClass, State};
use embassy_usb::driver::EndpointError;
use embassy_usb::{Builder, Config};
use embedded_graphics::mono_font::ascii::FONT_6X10;
use embedded_graphics::mono_font::MonoTextStyle;
use embedded_graphics::pixelcolor::BinaryColor;
use embedded_graphics::prelude::{DrawTarget, Point};
use embedded_graphics::{pixelcolor, Drawable};
use keyer_lib::debouncer::{Action, Debouncer};
use keyer_lib::keyer::{KeyEvent, Keyer, KeyerMode};
use keyer_lib::player;
use keyer_lib::player::Player;
use keyer_pico::{current_micro, current_nano, PaddleDebouncer};
use log::{info, log};
use ssd1306_async::i2c_interface::I2CInterface;
use ssd1306_async::mode::BufferedGraphicsMode;
use ssd1306_async::prelude::DisplaySize128x64;
use ssd1306_async::Ssd1306;
use {defmt_rtt as _, panic_probe as _};

bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => UsbIH<USB>;
    I2C1_IRQ => I2cIH<I2C1>;
});

const LONG_PRESS_TIME: u64 = 1_000_000; /* 1s */

/// Global switch controlling whether the OLED screen is enabled at power-on.
/// Set to `false` to disable the screen (skips display init + startup screen).
const ENABLE_SCREEN: bool = true;
const DEFAULT_WPM: u32 = 21;

static LED_STATE: Signal<ThreadModeRawMutex, bool> = Signal::new();
static KEY_STATE: Signal<ThreadModeRawMutex, bool> = Signal::new();
static KEYER_CONFIG_UPDATE: Signal<ThreadModeRawMutex, ()> = Signal::new();
static KEYER_CONFIG: Mutex<ThreadModeRawMutex, KeyerConfig> = Mutex::new(KeyerConfig::default());
static KEYER_WPM: AtomicU32 = AtomicU32::new(DEFAULT_WPM);

static UPDATE_DISPLAY: Signal<ThreadModeRawMutex, ()> = Signal::new();
static DISPLAY_ON: AtomicBool = AtomicBool::new(false);
static PLAY_CW: Signal<ThreadModeRawMutex, ()> = Signal::new();

struct KeyerConfig {
    wpm: u32,
    mode: KeyerMode,
}

impl const Default for KeyerConfig {
    fn default() -> Self {
        Self {
            wpm: DEFAULT_WPM,
            mode: KeyerMode::Ultimatic,
        }
    }
}

impl KeyerConfig {
    fn create_keyer(&self) -> Keyer {
        Keyer::new(self.wpm as _, self.mode)
    }
}

struct KeyOut {
    pwm_buzzer: Pwm<'static>,
    pwm_config: pwm::Config,
    pin_out: Output<'static>,
}

#[repr(u8)]
enum AppMode {
    Keyer,
    Settings,
}

static APP_MODE: AtomicU8 = AtomicU8::new(AppMode::Keyer as _);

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

    let i2c = i2c::I2c::new_async(p.I2C1, p.PIN_7, p.PIN_6, Irqs, {
        let mut c = i2c::Config::default();
        c.frequency = 400_000;
        c
    });
    let mut btn1 = Input::new(p.PIN_8, Pull::Up);
    let mut btn2 = Input::new(p.PIN_5, Pull::Up);
    let mut btn3 = Input::new(p.PIN_9, Pull::Up);
    let led = Output::new(p.PIN_25, Level::Low);

    if ENABLE_SCREEN {
        let mut display = init_display(i2c).await;
        show_startup_display(&mut display).await;
        spawner.spawn(unwrap!(display_task(display)));
    }

    let driver = Driver::new(p.USB, Irqs);
    spawner.spawn(unwrap!(logger_task(driver)));
    spawner.spawn(unwrap!(led_loop(led)));
    spawner.spawn(unwrap!(cw_player_task()));
    spawner.spawn(unwrap!(button_handler((btn1, btn2, btn3))));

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

    let mut keyer = KEYER_CONFIG.lock().await.create_keyer();

    loop {
        // // disable the keyer when in settings mode
        // if APP_MODE.load(Ordering::Acquire) != AppMode::Keyer as u8 {
        //     while APP_MODE.load(Ordering::Acquire) != AppMode::Keyer as u8 {
        //         yield_now().await;
        //     }
        // }

        // Keyer config update
        if KEYER_CONFIG_UPDATE.signaled() {
            KEYER_CONFIG_UPDATE.reset();
            keyer = KEYER_CONFIG.lock().await.create_keyer();
        }

        // Start keyer scanning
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
        }

        // TODO: a reliable idle detection
        // if keyer.is_idle() {
        //     select(dit_pin.wait_for_any_edge(), dah_pin.wait_for_any_edge()).await;
        // }
        yield_now().await;
    }
}

#[embassy_executor::task]
async fn cw_player_task() {
    let mut playing = false;

    loop {
        PLAY_CW.wait().await;
        if !playing {
            playing = true;

            let mut player = Player::new(23.0);
            player.set_code(
                "-.-. --.-/-.-. --.-/-.-. --.-/-.. ./-... -.. ....- .-- -- --.-/.--. ... ./-.-",
            );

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
                yield_now().await;
            }
            playing = false;
        }
    }
}

#[embassy_executor::task]
async fn button_handler(mut buttons: (Input<'static>, Input<'static>, Input<'static>)) {
    let long_press = Signal::<ThreadModeRawMutex, ()>::new();
    let short_press = Signal::<ThreadModeRawMutex, ()>::new();

    let long_press_detector = async {
        loop {
            buttons.1.wait_for_falling_edge().await;
            Timer::after_millis(8).await;
            if buttons.1.is_high() {
                // fake wake
                continue;
            }
            info!("middle button level: {}", buttons.1.get_level() as u8);
            let start = current_micro();
            loop {
                if buttons.1.is_high() {
                    // premature released; this is a short press
                    short_press.signal(());
                    break;
                }
                let pressed_duration = current_micro() - start;
                if pressed_duration > LONG_PRESS_TIME {
                    // long press!
                    long_press.signal(());
                    // now goto the `wait_for_falling_edge` call and wait for the next long press
                    break;
                }
                yield_now().await;
            }
        }
    };

    let long_press_fut = async {
        loop {
            long_press.wait().await;
            let app_mode = APP_MODE.load(Ordering::Acquire);
            match app_mode {
                x if x == AppMode::Keyer as u8 => {
                    APP_MODE.store(AppMode::Settings as u8, Ordering::Release);
                    DISPLAY_ON.store(true, Ordering::Release);
                }
                x if x == AppMode::Settings as u8 => {
                    APP_MODE.store(AppMode::Keyer as u8, Ordering::Release);
                    DISPLAY_ON.store(false, Ordering::Release);
                }
                _ => {}
            }

            UPDATE_DISPLAY.signal(());
        }
    };

    let short_press_fut = async {
        loop {
            short_press.wait().await;
            if APP_MODE.load(Ordering::Acquire) != AppMode::Settings as u8 {
                continue;
            }

            settings::toggle_cursor().await;

            UPDATE_DISPLAY.signal(());
        }
    };

    let nav_btn_fut = async {
        loop {
            select(
                buttons.0.wait_for_falling_edge(),
                buttons.2.wait_for_falling_edge(),
            )
            .await;
            Timer::after_millis(8).await;
            if buttons.0.is_high() && buttons.2.is_high() {
                // fake wake
                continue;
            }

            // special handling for "play cw"
            if buttons.2.is_low() && buttons.0.is_high() && APP_MODE.load(Ordering::Acquire) == AppMode::Keyer as u8 {
                PLAY_CW.signal(());
                continue
            }

            info!("nav button update");
            if APP_MODE.load(Ordering::Acquire) != AppMode::Settings as u8 {
                continue;
            }

            if buttons.0.is_low() {
                settings::on_nav_button(NavDirection::Prev).await;
            }
            if buttons.2.is_low() {
                settings::on_nav_button(NavDirection::Next).await;
            }

            UPDATE_DISPLAY.signal(());

            // debounce is needed
            // Timer::after_millis(32).await;
        }
    };

    join4(
        long_press_detector,
        long_press_fut,
        short_press_fut,
        nav_btn_fut,
    )
    .await;

    unreachable!();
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

type Ssd1306Display = Ssd1306<
    I2CInterface<I2c<'static, I2C1, Async>>,
    DisplaySize128x64,
    BufferedGraphicsMode<DisplaySize128x64>,
>;

#[embassy_executor::task]
async fn display_task(mut display: Ssd1306Display) {
    let style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
    let text = embedded_graphics::text::Text::new("CW Keyer", Point::new(10, 10), style);
    _ = text.draw(&mut display);
    _ = display.flush().await;

    loop {
        UPDATE_DISPLAY.wait().await;

        display.clear();
        display.flush().await.unwrap();
        display
            .set_display_on(DISPLAY_ON.load(Ordering::Acquire))
            .await
            .unwrap();

        let menu_index = settings::MENU_INDEX.load(Ordering::Acquire);
        let guard = settings::MENU_ENTRIES.lock().await;
        let name_str = guard[menu_index].as_ref();
        let value_str = settings::menu_value_string(&guard[menu_index]);
        draw_settings_screen(
            &mut display,
            (menu_index + 1) as _,
            name_str,
            value_str.as_str(),
            settings::CursorState::from_repr(settings::CURSOR_STATE.load(Ordering::Acquire))
                .unwrap_or_default(),
        )
        .unwrap();
        display.flush().await.unwrap();
    }
}

async fn init_display(i2c: I2c<'static, I2C1, embassy_rp::i2c::Async>) -> Ssd1306Display {
    use ssd1306_async::prelude::*;
    let display_interface = I2CDisplayInterface::new(i2c);
    let mut display = ssd1306_async::Ssd1306::new(
        display_interface,
        DisplaySize128x64,
        DisplayRotation::Rotate0,
    )
    .into_buffered_graphics_mode();
    _ = display.init().await;
    _ = display.set_brightness(Brightness::BRIGHTEST).await;
    _ = display.set_display_on(true).await;
    display
}

async fn show_startup_display(display: &mut Ssd1306Display) {
    display.set_display_on(true).await.unwrap();
    draw_cw_keyer_title(display).unwrap();
    display.flush().await.unwrap();
    Timer::after_millis(600).await;
    draw_cw_keyer_callsign(display).unwrap();
    display.flush().await.unwrap();
    Timer::after_millis(600).await;
    let wpm = KEYER_WPM.load(Ordering::Acquire);
    draw_cw_keyer_info(display, &KeyerMode::Ultimatic, wpm).unwrap();
    display.flush().await.unwrap();
    Timer::after_secs(1).await;
    display.set_display_on(false).await.unwrap();
}

mod display_draw {
    use core::fmt::Write;

    use crate::settings;
    use crate::settings::CursorState;
    use embedded_graphics::{
        mono_font::{ascii::FONT_6X10, iso_8859_16::FONT_8X13_BOLD, MonoTextStyle},
        pixelcolor::BinaryColor,
        prelude::*,
        primitives::{Line, PrimitiveStyle, PrimitiveStyleBuilder, Rectangle},
        text::{Alignment, Text},
    };
    use heapless::String;
    use keyer_lib::keyer::KeyerMode;

    /// Draw the title "CW Keyer" at the top.
    pub fn draw_cw_keyer_title<D: DrawTarget<Color = BinaryColor>>(
        display: &mut D,
    ) -> Result<(), D::Error> {
        let center_x = display.bounding_box().center().x;

        let title_style = MonoTextStyle::new(&FONT_8X13_BOLD, BinaryColor::On);
        Text::with_alignment(
            "CW Keyer",
            Point::new(center_x, 20),
            title_style,
            Alignment::Center,
        )
        .draw(display)?;

        // separator line
        Line::new(Point::new(24, 32), Point::new(104, 32))
            .into_styled(PrimitiveStyle::with_stroke(BinaryColor::On, 1))
            .draw(display)?;

        Ok(())
    }

    /// Draw the callsign below the separator, centered.
    pub fn draw_cw_keyer_callsign<D: DrawTarget<Color = BinaryColor>>(
        display: &mut D,
    ) -> Result<(), D::Error> {
        let center_x = display.bounding_box().center().x;

        // separator line
        Line::new(Point::new(24, 32), Point::new(104, 32))
            .into_styled(PrimitiveStyle::with_stroke(BinaryColor::On, 1))
            .draw(display)?;

        // callsign
        let callsign_style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
        Text::with_alignment(
            "BD4WMQ",
            Point::new(center_x, 52),
            callsign_style,
            Alignment::Center,
        )
        .draw(display)?;

        Ok(())
    }

    /// Draw mode & WPM info page (clears screen first).
    pub fn draw_cw_keyer_info<D: DrawTarget<Color = BinaryColor>>(
        display: &mut D,
        mode: &KeyerMode,
        wpm: u32,
    ) -> Result<(), D::Error> {
        display.clear(BinaryColor::Off)?;

        let center_x = display.bounding_box().center().x;
        let style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);

        let keyer_mode_str = match *mode {
            KeyerMode::IambicA => "Iambic A",
            KeyerMode::IambicB => "Iambic B",
            KeyerMode::Ultimatic => "Ultimatic",
            KeyerMode::Straight => "Straight",
        };

        // Build "Mode: ..." string
        let mut mode_str: String<32> = String::new();
        write!(mode_str, "Mode: {}", keyer_mode_str).ok();

        // Build "WPM: ..." string
        let mut wpm_str: String<32> = String::new();
        write!(wpm_str, "WPM: {}", wpm).ok();

        Text::with_alignment(
            &mode_str,
            Point::new(center_x, 30),
            style,
            Alignment::Center,
        )
        .draw(display)?;

        Text::with_alignment(&wpm_str, Point::new(center_x, 46), style, Alignment::Center)
            .draw(display)?;

        Ok(())
    }

    pub fn draw_settings_screen<D: DrawTarget<Color = BinaryColor>>(
        display: &mut D,
        index: u32,
        name: &str,
        value: &str,
        cursor: settings::CursorState,
    ) -> Result<(), D::Error> {
        display.clear(BinaryColor::Off).ok();

        let center_x = display.bounding_box().center().x;

        // Index number at top-left
        let small_style = MonoTextStyle::new(&FONT_6X10, BinaryColor::On);
        let mut index_str: String<8> = String::new();
        write!(index_str, "{}", index).ok();
        Text::new(&index_str, Point::new(8, 12), small_style).draw(display)?;

        // Small "Settings" title, centered
        Text::with_alignment(
            "Settings",
            Point::new(center_x, 12),
            small_style,
            Alignment::Center,
        )
        .draw(display)?;

        // Separator
        Line::new(Point::new(24, 16), Point::new(104, 16))
            .into_styled(PrimitiveStyle::with_stroke(BinaryColor::On, 1))
            .draw(display)?;

        // Build "[Name]" and "[Value]" strings
        let mut name_str: String<32> = String::new();
        match cursor {
            CursorState::OnTitle => write!(name_str, "[{}]", name).ok(),
            CursorState::OnValue => write!(name_str, "{}", name).ok(),
        };
        let mut value_str: String<32> = String::new();
        match cursor {
            CursorState::OnTitle => write!(value_str, "{}", value).ok(),
            CursorState::OnValue => write!(value_str, "[{}]", value).ok(),
        };

        // Setting name — big bold, the focus
        let big_style = MonoTextStyle::new(&FONT_8X13_BOLD, BinaryColor::On);
        Text::with_alignment(
            &name_str,
            Point::new(center_x, 35),
            big_style,
            Alignment::Center,
        )
        .draw(display)?;

        // Setting value — smaller
        Text::with_alignment(
            &value_str,
            Point::new(center_x, 50),
            small_style,
            Alignment::Center,
        )
        .draw(display)?;

        Ok(())
    }
}

pub mod settings {
    use crate::DEFAULT_WPM;
    use crate::{KEYER_CONFIG, KEYER_CONFIG_UPDATE};
    use core::fmt;
    use core::str::FromStr;
    use core::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
    use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
    use embassy_sync::mutex::Mutex;
    use keyer_lib::keyer::KeyerMode;
    use strum_macros::{AsRefStr, FromRepr, IntoStaticStr};

    #[derive(AsRefStr)]
    pub enum Menu {
        #[strum(serialize = "Keyer Mode")]
        Mode { index: usize },
        #[strum(serialize = "WPM")]
        Wpm(u32),
    }

    static KEYER_MODES: [KeyerMode; 4] = [
        KeyerMode::IambicA,
        KeyerMode::IambicB,
        KeyerMode::Ultimatic,
        KeyerMode::Straight,
    ];

    pub static MENU_ENTRIES: Mutex<ThreadModeRawMutex, [Menu; 2]> =
        Mutex::new([Menu::Mode { index: 2 /* Ultimatic is the default */ }, Menu::Wpm(DEFAULT_WPM)]);
    pub static MENU_INDEX: AtomicUsize = AtomicUsize::new(0);

    pub enum NavDirection {
        Prev,
        Next,
    }

    #[repr(u8)]
    #[derive(FromRepr, Default)]
    pub enum CursorState {
        #[default]
        OnTitle,
        OnValue,
    }

    pub static CURSOR_STATE: AtomicU8 = AtomicU8::new(CursorState::OnTitle as _);

    pub async fn toggle_cursor() {
        let old = CursorState::from_repr(CURSOR_STATE.load(Ordering::Acquire)).unwrap_or_default();
        let new = match old {
            CursorState::OnTitle => CursorState::OnValue,
            CursorState::OnValue => CursorState::OnTitle,
        };
        CURSOR_STATE.store(new as u8, Ordering::Release);
    }

    pub async fn on_nav_button(direction: NavDirection) {
        let cursor_state =
            CursorState::from_repr(CURSOR_STATE.load(Ordering::Acquire)).unwrap_or_default();
        match cursor_state {
            CursorState::OnTitle => on_nav_button_cursor_title(direction).await,
            CursorState::OnValue => on_nav_button_cursor_value(direction).await,
        }
    }

    async fn on_nav_button_cursor_title(direction: NavDirection) {
        let entry_len = MENU_ENTRIES.lock().await.len();
        let mut new_index = MENU_INDEX.load(Ordering::Acquire);
        match direction {
            NavDirection::Prev => {
                if new_index == 0 {
                    new_index = entry_len - 1;
                } else {
                    new_index -= 1;
                }
            }
            NavDirection::Next => {
                new_index += 1;
                if new_index >= entry_len {
                    new_index = 0;
                }
            }
        }
        MENU_INDEX.store(new_index, Ordering::Release);
    }

    async fn on_nav_button_cursor_value(direction: NavDirection) {
        let mut guard = MENU_ENTRIES.lock().await;
        let menu = &mut guard.as_mut()[MENU_INDEX.load(Ordering::Acquire)];
        match menu {
            Menu::Mode { index } => {
                match direction {
                    NavDirection::Prev => {
                        if *index == 0 {
                            *index = KEYER_MODES.len() - 1;
                        } else {
                            *index -= 1;
                        }
                    }
                    NavDirection::Next => {
                        *index += 1;
                        if *index >= KEYER_MODES.len() {
                            *index = 0;
                        }
                    }
                }
                KEYER_CONFIG.lock().await.mode = KEYER_MODES[*index];
                KEYER_CONFIG_UPDATE.signal(());
            }
            Menu::Wpm(wpm) => {
                match direction {
                    NavDirection::Prev => {
                        if *wpm > 1 {
                            *wpm -= 1;
                        }
                    }
                    NavDirection::Next => {
                        *wpm += 1;
                    }
                }
                KEYER_CONFIG.lock().await.wpm = *wpm;
                KEYER_CONFIG_UPDATE.signal(());
            }
        }
    }

    pub fn menu_value_string(menu: &Menu) -> heapless::String<32> {
        match menu {
            Menu::Mode { index } => {
                let s = match KEYER_MODES[*index] {
                    KeyerMode::IambicA => "Iambic A",
                    KeyerMode::IambicB => "Iambic B",
                    KeyerMode::Ultimatic => "Ultimatic",
                    KeyerMode::Straight => "Straight",
                };
                heapless::String::<32>::from_str(s).unwrap()
            }
            Menu::Wpm(wpm) => {
                let mut s = heapless::String::<32>::new();
                use fmt::Write;
                write!(&mut s, "{}", *wpm).unwrap();
                s
            }
        }
    }
}
