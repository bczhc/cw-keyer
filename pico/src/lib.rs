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

/// Input -> cancellation debouncer -> quirk debouncer -> debounced
pub struct PaddleDebouncer {
    input: Input<'static>,

    cancellation: debouncer::CancellationDebouncer,
    cancellation_debounced: bool,

    quirk: debouncer::Debouncer,
    quirk_debounced: bool,
}

impl PaddleDebouncer {
    pub fn new(input: Input<'static>) -> Self {
        Self {
            input,
            quirk: debouncer::Debouncer::new(),
            cancellation: debouncer::CancellationDebouncer::new(),
            cancellation_debounced: false,
            quirk_debounced: false,
        }
    }

    #[inline(always)]
    pub fn tick(&mut self) -> Option<Action> {
        let now = current_micro();

        let emit = self.cancellation.poll(now, self.input.is_low());
        if let Some(e) = emit {
            self.cancellation_debounced = matches!(e, Action::Down);
        }

        let emit = self.quirk.poll(now, self.cancellation_debounced);
        if let Some(e) = emit {
            self.quirk_debounced = matches!(e, Action::Down);
        }

        emit
    }

    #[inline(always)]
    pub fn final_debounced(&self) -> bool {
        self.quirk_debounced
    }
}
