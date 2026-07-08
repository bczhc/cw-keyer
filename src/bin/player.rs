use keyer_lib::player::{Player, State};
use std::thread;
use std::time::{Duration, Instant};

fn main() {
    let code = "-.-. --.-/-.-. --.-/-.. ./-... -.. ....- .-- -- --.-/.--. ... ./-.-";
    let mut player = Player::new(25.0);
    player.set_code(code);

    thread::sleep(Duration::from_secs_f32(0.5));
    let start = Instant::now();
    loop {
        let now = start.elapsed().as_micros() as u64;
        let event = player.tick(now);
        if let Some(e) = event {
            println!("{}", e.as_str());
            if player.state() == &State::Idle {
                break;
            }
        }
    }
}
