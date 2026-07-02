#![no_std]
#![feature(decl_macro)]

use embassy_rp::gpio::Input;
use keyer_lib::debouncer;
use keyer_lib::debouncer::Action;

#[inline(always)]
pub fn current_nano() -> u64 {
    embassy_time::Instant::now().as_nanos()
}

#[inline(always)]
pub fn current_micro() -> u64 {
    embassy_time::Instant::now().as_micros()
}

/// Spin delay.
pub macro delay_ms($m:expr) {{
    let start = current_nano();
    loop {
        if current_nano() - start >= $m * 1_000_000 {
            break;
        }
    }
}}

pub struct PaddleDebouncer {
    input: Input<'static>,
    debouncer: debouncer::Debouncer,
    /// true = pressed
    debounced: bool,
}

impl PaddleDebouncer {
    pub fn new(input: Input<'static>) -> Self {
        Self {
            input,
            debounced: false,
            debouncer: debouncer::Debouncer::new(),
        }
    }

    #[inline(always)]
    pub fn tick(&mut self) -> Option<Action> {
        let now = current_micro();
        let emit = self.debouncer.poll(now, self.input.is_low());
        if let Some(e) = emit {
            match e {
                Action::Down => self.debounced = true,
                Action::Up => self.debounced = false,
            }
        }

        emit
    }

    #[inline(always)]
    pub fn debounced(&self) -> bool {
        self.debounced
    }
}
