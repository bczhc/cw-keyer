use keyer_lib::keyer::{KeyEvent, Keyer, KeyerMode};

const WPM: f64 = 30.0;

/// Dit length in microseconds.
fn dit() -> u64 {
    (1_200_000.0 / WPM) as u64
}

/// Dah length in microseconds.
fn dah() -> u64 {
    3 * dit()
}

/// Inter-element gap in microseconds.
fn ie() -> u64 {
    dit()
}

/// Run the keyer from `start` to `start + duration` with 1 ms steps.
fn drain(keyer: &mut Keyer, start: u64, duration: u64) -> Vec<(u64, KeyEvent)> {
    let mut out = Vec::new();
    let dt: u64 = 1000; // 1 ms
    let end = start + duration;
    let mut t = start;
    while t <= end {
        for e in keyer.tick(t) {
            out.push((t, e));
        }
        t += dt;
    }
    out
}

/// Extract dit/dah sequence from KeyOn/KeyOff events by duration.
fn key_sequence(events: &[(u64, KeyEvent)]) -> Vec<String> {
    let d = dit() as f64;
    let mut seq = Vec::new();
    let mut down: Option<u64> = None;
    for (t, e) in events {
        match e {
            KeyEvent::KeyOn => down = Some(*t),
            KeyEvent::KeyOff => {
                if let Some(down_t) = down.take() {
                    let dur = (t - down_t) as f64;
                    if (dur - d).abs() < d * 0.4 {
                        seq.push("dit".into());
                    } else {
                        seq.push("dah".into());
                    }
                }
            }
            _ => {}
        }
    }
    seq
}

#[test]
fn ultimatic_squeeze_dah_then_dit() {
    let mut k = Keyer::new(WPM, KeyerMode::Ultimatic);
    k.set_dah(true, 0);
    k.set_dit(true, 3000);
    let events = drain(&mut k, 0, (dah() + ie() + dit() + ie()) * 2);
    let seq = key_sequence(&events);
    assert!(seq.len() >= 2, "expected at least 2 elements, got {:?}", seq);
    assert_eq!(seq[0], "dah");
    assert_eq!(seq[1], "dit");
}

#[test]
fn ultimatic_quick_tap() {
    let mut k = Keyer::new(WPM, KeyerMode::Ultimatic);
    k.set_dah(true, 0);
    k.tick(0);

    let tap_t = dah() / 2;
    let dt: u64 = 1000;
    let mut t = dt;
    let mut tap_done = false;
    let mut events = Vec::new();
    let end = (dah() + ie()) * 5;
    while t <= end {
        if !tap_done && t >= tap_t {
            k.set_dit(true, t);
            k.set_dit(false, t + 5000);
            tap_done = true;
        }
        for e in k.tick(t) {
            events.push((t, e));
        }
        t += dt;
    }
    let seq = key_sequence(&events);
    assert!(seq.contains(&"dit".into()), "expected a dit from quick tap, got {:?}", seq);
}

#[test]
fn ultimatic_no_extra_on_release() {
    let mut k = Keyer::new(WPM, KeyerMode::Ultimatic);
    k.set_dit(true, 0);
    k.set_dah(true, 1000);

    let dt: u64 = 1000;
    let mut t = 0u64;
    let mut events = Vec::new();
    let release_time = dah() * 5 / 2;
    let mut released = false;
    let end = (dah() + ie()) * 5;
    while t <= end {
        if !released && t >= release_time {
            k.set_dit(false, t);
            k.set_dah(false, t);
            released = true;
        }
        for e in k.tick(t) {
            events.push((t, e));
        }
        t += dt;
    }
    let key_downs_after_release = events
        .iter()
        .filter(|(t, e)| *t >= release_time && matches!(e, KeyEvent::KeyOn))
        .count();
    assert_eq!(key_downs_after_release, 0);
}

#[test]
fn iambic_b_squeeze_alternates() {
    let mut k = Keyer::new(WPM, KeyerMode::IambicB);
    k.set_dit(true, 0);
    k.set_dah(true, 0);
    let events = drain(&mut k, 0, (dit() + ie() + dah() + ie()) * 2);
    let seq = key_sequence(&events);
    assert!(seq.len() >= 3, "expected alternating, got {:?}", seq);
}

#[test]
fn iambic_a_squeeze_alternates() {
    let mut k = Keyer::new(WPM, KeyerMode::IambicA);
    k.set_dit(true, 0);
    k.set_dah(true, 0);
    let events = drain(&mut k, 0, (dit() + ie() + dah() + ie()) * 2);
    let seq = key_sequence(&events);
    assert!(seq.len() >= 3, "expected alternating, got {:?}", seq);
}

#[test]
fn char_space_event() {
    let mut k = Keyer::new(WPM, KeyerMode::IambicB);
    // One element then release — silence lets char deadline fire
    k.set_dah(true, 0);
    let dt: u64 = 1000;
    let mut t = 0u64;
    let mut released = false;
    let mut events = Vec::new();
    let end = dah() + 4 * ie() + 10_000;
    while t <= end {
        if !released && t >= dah() / 2 {
            k.set_dah(false, t);
            released = true;
        }
        for e in k.tick(t) {
            events.push((t, e));
        }
        t += dt;
    }
    let chars: Vec<_> = events.iter().filter(|(_, e)| matches!(e, KeyEvent::CharSpace)).collect();
    assert!(!chars.is_empty(), "expected CharSpace event, got {:?}", events);
}

#[test]
fn word_space_event() {
    let mut k = Keyer::new(WPM, KeyerMode::IambicB);
    // One element then long silence — word deadline fires
    k.set_dah(true, 0);
    let dt: u64 = 1000;
    let mut t = 0u64;
    let mut released = false;
    let mut events = Vec::new();
    let end = dah() + 8 * ie() + 10_000;
    while t <= end {
        if !released && t >= dah() / 2 {
            k.set_dah(false, t);
            released = true;
        }
        for e in k.tick(t) {
            events.push((t, e));
        }
        t += dt;
    }
    let words: Vec<_> = events.iter().filter(|(_, e)| matches!(e, KeyEvent::WordSpace)).collect();
    assert!(!words.is_empty(), "expected WordSpace event, got {:?}", events);
}

#[test]
fn no_char_while_sending() {
    let mut k = Keyer::new(WPM, KeyerMode::IambicB);
    // Continuous sending — char should NOT fire
    k.set_dah(true, 0);
    let events = drain(&mut k, 0, (dah() + ie()) * 3);
    let chars: Vec<_> = events.iter().filter(|(_, e)| matches!(e, KeyEvent::CharSpace)).collect();
    assert!(chars.is_empty(), "no CharSpace while sending, got {:?}", events);
}

#[test]
fn straight_short_press_is_dit() {
    let mut k = Keyer::new(WPM, KeyerMode::Straight);
    let dt: u64 = 1000;
    let mut t = 0u64;
    let mut events = Vec::new();

    // Press and release quickly (shorter than dah * 2/3)
    k.set_dit(true, 0);
    let release_time = dit() / 2; // well under the dah*2/3 threshold
    let mut released = false;
    let end = 5 * ie();
    while t <= end {
        if !released && t >= release_time {
            k.set_dit(false, t);
            released = true;
        }
        for e in k.tick(t) {
            events.push((t, e));
        }
        t += dt;
    }

    let dits: Vec<_> = events.iter().filter(|(_, e)| matches!(e, KeyEvent::Dit)).collect();
    assert!(!dits.is_empty(), "short hold should emit Dit, got {:?}", events);
    let dahs: Vec<_> = events.iter().filter(|(_, e)| matches!(e, KeyEvent::Dah)).collect();
    assert!(dahs.is_empty(), "short hold should NOT emit Dah, got {:?}", events);
}

#[test]
fn straight_long_press_is_dah() {
    let mut k = Keyer::new(WPM, KeyerMode::Straight);
    let dt: u64 = 1000;
    let mut t = 0u64;
    let mut events = Vec::new();

    // Press and hold longer than dah * 2/3
    k.set_dit(true, 0);
    let release_time = dah() * 4 / 5; // above the threshold (dah * 2/3 ≈ 0.667*dah)
    let mut released = false;
    let end = dah() + 5 * ie();
    while t <= end {
        if !released && t >= release_time {
            k.set_dit(false, t);
            released = true;
        }
        for e in k.tick(t) {
            events.push((t, e));
        }
        t += dt;
    }

    let dahs: Vec<_> = events.iter().filter(|(_, e)| matches!(e, KeyEvent::Dah)).collect();
    assert!(!dahs.is_empty(), "long hold should emit Dah, got {:?}", events);
}

#[test]
fn straight_key_down_on_press_up_on_release() {
    let mut k = Keyer::new(WPM, KeyerMode::Straight);

    // Press
    k.set_dit(true, 0);
    let ev = k.tick(0);
    assert!(ev.iter().any(|e| matches!(e, KeyEvent::KeyOn)), "should emit KeyDown on press, got {:?}", ev);
    assert!(!ev.iter().any(|e| matches!(e, KeyEvent::KeyOff)), "no KeyUp yet");

    // Release
    k.set_dit(false, 100_000);
    let ev = k.tick(100_000);
    assert!(ev.iter().any(|e| matches!(e, KeyEvent::KeyOff)), "should emit KeyUp on release");
}
