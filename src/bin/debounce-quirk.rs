//! Debounce filter demo — reads paddle events from stdin, writes debounced
//! output to stdout.
//!
//! ## stdin / stdout (one per line)
//!   dit down  /  dit up
//!   dah down  /  dah up
//!
//! ## Architecture (MCU style)
//! One background thread simulates GPIO by reading stdin lines and writing
//! atomic globals.  The main loop polls those globals and runs the debounce
//! state machine — the same pattern you'd use on a microcontroller reading
//! real pins.

use std::io::{self, stdout, BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use keyer_lib::debouncer::{Action, Debouncer};

// ── constants ────────────────────────────────────────────────────────

const POST_UP_INHIBIT: f64 = 0.006; // 6 ms — release-bounce suppression
const MIN_DIT_DURATION: f64 = 0.020; // 20 ms
const MIN_DAH_DURATION: f64 = 0.020; // 20 ms
const TICK_INTERVAL: Duration = Duration::from_micros(100);

// ── "GPIO" globals (set by the reader thread) ────────────────────────

static DIT_PRESSED: AtomicBool = AtomicBool::new(false);
static DAH_PRESSED: AtomicBool = AtomicBool::new(false);

// ── main ─────────────────────────────────────────────────────────────

fn main() -> io::Result<()> {
    // Background thread: read stdin, update "GPIO" globals.
    thread::spawn(|| {
        let stdin = io::stdin().lock();
        for line in stdin.lines() {
            let line = match line {
                Ok(l) => l,
                Err(_) => break,
            };
            match line.trim() {
                "dit down" => DIT_PRESSED.store(true, Ordering::Relaxed),
                "dit up" => DIT_PRESSED.store(false, Ordering::Relaxed),
                "dah down" => DAH_PRESSED.store(true, Ordering::Relaxed),
                "dah up" => DAH_PRESSED.store(false, Ordering::Relaxed),
                _ => {}
            }
        }
    });

    let start = Instant::now();
    let mut stdout = stdout().lock();

    let mut dit = Debouncer::new(POST_UP_INHIBIT, MIN_DIT_DURATION);
    let mut dah = Debouncer::new(POST_UP_INHIBIT, MIN_DAH_DURATION);

    loop {
        let now = start.elapsed().as_secs_f64();

        // Read "GPIO" pins.
        let dit_pin = DIT_PRESSED.load(Ordering::Relaxed);
        let dah_pin = DAH_PRESSED.load(Ordering::Relaxed);

        // Run debounce state machines.
        emit(&mut stdout, "dit", dit.poll(now, dit_pin))?;
        emit(&mut stdout, "dah", dah.poll(now, dah_pin))?;

        thread::sleep(TICK_INTERVAL);
    }
}

// ── helper ───────────────────────────────────────────────────────────

fn emit(stdout: &mut impl Write, label: &str, action: Option<Action>) -> io::Result<()> {
    if let Some(a) = action {
        let word = match a {
            Action::Down => "down",
            Action::Up => "up",
        };
        writeln!(stdout, "{label} {word}")?;
        stdout.flush()?;
    }
    Ok(())
}
