//! Per-paddle debounce filter with two independent layers.
//!
//! **Layer 1 — Post-up inhibit**
//! After an up event is emitted, any down arriving within `post_up_inhibit`
//! seconds is silently dropped.  This catches "release bounce".
//!
//! **Layer 2 — Minimum press duration**
//! When the first down survives layer 1 the filter immediately echoes it,
//! then starts a timer.  Any up / down events while the timer is running
//! are absorbed (only the *latest* paddle state is remembered).
//! Once the timer expires:
//!
//! - If the paddle is still held → wait for the physical up.
//! - If the paddle has already been released → emit up right away.
//!
//! ## Usage (polling style, MCU-friendly)
//!
//! ```ignore
//! let mut deb = Debouncer::new(0.006, 0.020);
//! loop {
//!     let now = ...;
//!     let pin = read_gpio();  // true = pressed
//!     if let Some(action) = deb.poll(now, pin) {
//!         match action {
//!             Action::Down => { /* ... */ }
//!             Action::Up   => { /* ... */ }
//!         }
//!     }
//! }
//! ```

// ── public types ─────────────────────────────────────────────────────

/// What the debouncer wants the outside world to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Down,
    Up,
}

/// Per-paddle debounce filter.
///
/// Call [`poll`](Debouncer::poll) on every tick with the current pin state.
/// Internally it detects edges and runs both debounce layers.
pub struct Debouncer {
    /// Layer 1 — post‑up inhibit window.
    last_up: Option<f64>,
    post_up_inhibit: f64,

    /// Layer 2 — minimum press duration state machine.
    state: State,
    min_duration: f64,

    /// Previous physical pin state (for edge detection).
    prev: bool,
}

// ── private ──────────────────────────────────────────────────────────

/// Layer‑2 state machine (minimum press duration).
enum State {
    Idle,
    Debouncing {
        deadline: f64,
        pressed: bool,
    },
    Down,
}

// ── impl ─────────────────────────────────────────────────────────────

impl Debouncer {
    /// Create a new debouncer.
    ///
    /// - `post_up_inhibit` — seconds after an up during which incoming downs
    ///   are suppressed (layer 1, typically ~6 ms).
    /// - `min_duration` — minimum press duration in seconds (layer 2,
    ///   typically ~20 ms).
    pub fn new(post_up_inhibit: f64, min_duration: f64) -> Self {
        Self {
            last_up: None,
            post_up_inhibit,
            state: State::Idle,
            min_duration,
            prev: false,
        }
    }

    /// Call every tick with the current physical pin state.
    /// Returns the action to emit, if any.
    pub fn poll(&mut self, now: f64, pressed: bool) -> Option<Action> {
        let from_timer = self.tick(now);
        let from_edge = if pressed != self.prev {
            self.prev = pressed;
            self.handle(pressed, now)
        } else {
            None
        };
        from_timer.or(from_edge)
    }

    // ── private methods ──────────────────────────────────────────────

    /// Check timer expiry (layer 2).
    fn tick(&mut self, now: f64) -> Option<Action> {
        match self.state {
            State::Debouncing { deadline, pressed } if now >= deadline => match pressed {
                true => {
                    self.state = State::Down;
                    None
                }
                false => {
                    self.last_up = Some(now);
                    self.state = State::Idle;
                    Some(Action::Up)
                }
            },
            _ => None,
        }
    }

    /// Process a pin-level edge.
    fn handle(&mut self, down: bool, now: f64) -> Option<Action> {
        match self.state {
            State::Idle => {
                if !down {
                    return None; // spurious up
                }
                // Layer 1: post-up inhibit.
                if let Some(t_up) = self.last_up {
                    if now - t_up < self.post_up_inhibit {
                        return None;
                    }
                }
                self.state = State::Debouncing {
                    deadline: now + self.min_duration,
                    pressed: true,
                };
                Some(Action::Down)
            }

            State::Debouncing { deadline, .. } => {
                // Absorb — only remember the latest physical state.
                self.state = State::Debouncing {
                    deadline,
                    pressed: down,
                };
                None
            }

            State::Down => {
                if !down {
                    self.last_up = Some(now);
                    self.state = State::Idle;
                    Some(Action::Up)
                } else {
                    None // redundant down
                }
            }
        }
    }
}
