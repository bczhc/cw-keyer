//! Morse Code Player.
//!
//! All time unit is in microseconds.

const MAX_QUEUE_LENGTH: usize = 128;

pub struct Player {
    state: State,
    queue: heapless::Deque<Element, MAX_QUEUE_LENGTH>,
    unit: u64,
    key_state: bool,
}

#[derive(Eq, PartialEq, Copy, Clone)]
pub enum KeyEvent {
    On,
    Off,
}

impl KeyEvent {
    pub fn as_str(&self) -> &str {
        match self {
            KeyEvent::On => "key on",
            KeyEvent::Off => "key off",
        }
    }
}

#[repr(u8)]
#[derive(Copy, Clone, Eq, PartialEq)]
enum Element {
    Dit,
    Dah,
    CharSpace,
    WordSpace,
}

impl Element {
    fn from_u8_char(b: u8) -> Option<Self> {
        match b {
            b'.' => Some(Self::Dit),
            b'-' => Some(Self::Dah),
            b' ' => Some(Self::CharSpace),
            b'/' => Some(Self::WordSpace),
            _ => None,
        }
    }
}

impl Player {
    pub fn new(wpm: f64) -> Self {
        let unit = (1.2 / wpm * 1_000_000.0) as u64;
        Self {
            state: State::Idle,
            queue: Default::default(),
            unit,
            key_state: false,
        }
    }

    /// `code` is composed of `.` and `-` and ` `.
    pub fn set_code(&mut self, code: &str) {
        self.queue.clear();
        for &b in code.as_bytes() {
            if let Some(e) = Element::from_u8_char(b) {
                let _a = self.queue.push_back(e);
            }
        }
    }

    fn element_duration(&self, ele: Element) -> u64 {
        match ele {
            Element::Dit => self.unit,
            Element::Dah => self.unit * 3,
            Element::CharSpace => self.unit * 3,
            Element::WordSpace => self.unit * 7,
        }
    }

    fn inter_element_spacing(&self) -> u64 {
        self.unit
    }

    pub fn tick(&mut self, now: u64) -> Option<KeyEvent> {
        let mut key_event = None;
        let old_key_state = self.key_state;

        match self.state {
            State::Idle => {
                let Some(next_state) = self.consume_next_and_play(now) else {
                    return None;
                };
                self.state = next_state;
            }
            State::PlayingElement { start, end } => {
                if now <= end {
                    // playing state
                    self.key_state = true;
                } else {
                    // stop playing
                    self.key_state = false;
                    // the gap duration is determined by the next element
                    let front = self.queue.front();
                    match front {
                        Some(&Element::CharSpace) | Some(&Element::WordSpace) => {
                            self.state = self.consume_next_and_play(now).unwrap() /* the front element is present*/;
                        }
                        Some(_dit_or_dah) => {
                            self.state = State::Spacing {
                                start: now,
                                end: now + self.inter_element_spacing(),
                            }
                        }
                        None => {
                            // playing is finished
                            self.state = State::Idle;
                            key_event = Some(KeyEvent::Off);
                        }
                    };
                }
            }
            State::Spacing { start, end } => {
                if now <= end {
                    // spacing; do no-op
                } else {
                    let Some(next_state) = self.consume_next_and_play(now) else {
                        return None;
                    };
                    self.state = next_state;
                }
            }
        }

        if old_key_state != self.key_state {
            key_event = Some(match self.key_state {
                true => KeyEvent::On,
                false => KeyEvent::Off,
            });
        }
        key_event
    }

    fn consume_next_and_play(&mut self, now: u64) -> Option<State> {
        let Some(next) = self.queue.pop_front() else {
            return None;
        };
        let state = match next {
            Element::Dit | Element::Dah => State::PlayingElement {
                start: now,
                end: now + self.element_duration(next),
            },
            Element::CharSpace | Element::WordSpace => State::Spacing {
                start: now,
                end: now + self.element_duration(next),
            },
        };
        Some(state)
    }

    pub fn state(&self) -> &State {
        &self.state
    }
}

#[derive(Eq, PartialEq, Clone)]
pub enum State {
    Idle,
    PlayingElement { start: u64, end: u64 },
    Spacing { start: u64, end: u64 },
}
