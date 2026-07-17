#![no_std]
#![no_main]

use bitvec::prelude::Msb0;
use bitvec::view::BitView;
use defmt::{panic, unwrap, Format};
use embassy_executor::Spawner;
use embassy_futures::join::join;
use embassy_rp::gpio::{Input, Level, Output, Pull};
use embassy_rp::i2c::InterruptHandler as I2cInterruptHandler;
use embassy_rp::peripherals::{I2C1, USB};
use embassy_rp::pwm::Pwm;
use embassy_rp::usb::{Driver, Instance, InterruptHandler as UsbInterruptHandler};
use embassy_rp::{bind_interrupts, pwm};
use embassy_time::Timer;
use embassy_usb::class::cdc_acm::{CdcAcmClass, State};
use embassy_usb::driver::EndpointError;
use embassy_usb::{Builder, Config};
use embedded_graphics::mono_font::ascii::FONT_6X10;
use embedded_graphics::mono_font::MonoTextStyle;
use embedded_graphics::prelude::{Point, RgbColor};
use embedded_graphics::{pixelcolor, Drawable};
use keyer_lib::debouncer::Action;
use keyer_lib::keyer::{KeyEvent, Keyer, KeyerMode};
use keyer_pico::{current_micro, current_nano, PaddleDebouncer};
use log::{info, log};
use ssd1306_async::DataFormat;
use ssd1306_async::i2c_interface::I2CInterface;
use ssd1306_async::prelude::*;
use {defmt_rtt as _, panic_probe as _};

bind_interrupts!(struct Irqs {
    USBCTRL_IRQ => UsbInterruptHandler<USB>;
    I2C1_IRQ => I2cInterruptHandler<I2C1>;
});

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    let driver = Driver::new(p.USB, Irqs);
    spawner.spawn(unwrap!(logger_task(driver)));

    let mut btn_pin = Input::new(p.PIN_5, Pull::Up);

    // let random = include_bytes!("/tmp/12864");
    // display.draw(random).await.unwrap();
    // display.flush().await.unwrap();

    btn_pin.wait_for_low().await;

    info!("Set up display");

    use embassy_rp::i2c;
    let mut config = i2c::Config::default();
    config.frequency = 400_000;
    let i2c = i2c::I2c::new_async(p.I2C1, p.PIN_7, p.PIN_6, Irqs, config);

    let display_interface = I2CDisplayInterface::new(i2c);
    let mut display = ssd1306_async::Ssd1306::new(
        display_interface,
        DisplaySize128x64,
        DisplayRotation::Rotate0,
    )
    .into_buffered_graphics_mode();
    _ = display.init().await;
    let style = MonoTextStyle::new(&FONT_6X10, pixelcolor::BinaryColor::On);
    let text = embedded_graphics::text::Text::new("Hello", Point::new(20, 20), style);
    _ = text.draw(&mut display);
    _ = display.flush().await;
    Timer::after_secs(1).await;

    const SCREEN_BITS_LEN: usize = 128 * 64;
    let mut buf = [0_u8; SCREEN_BITS_LEN / 8];
    let bits_view = buf.view_bits_mut::<Msb0>();
    for i in 0..SCREEN_BITS_LEN {
        bits_view.set(i, bool::try_from((i % 2) as u8).unwrap());
    }
    _ = display.draw(&buf).await;
    _ = display.flush();

    Timer::after_secs(1).await;
    display.set_brightness(Brightness::BRIGHTEST).await;
    display.flush().await;

    loop {
        Timer::after_secs(1).await;
    }
}

#[embassy_executor::task]
async fn logger_task(driver: Driver<'static, USB>) {
    embassy_usb_logger::run!(1024, log::LevelFilter::Info, driver);
}
