use std::collections::HashMap;

trait Claim {
    fn limit(&self) -> Option<i64>;

    fn covers(&self, amount: i64) -> bool {
        self.limit().unwrap_or(100) >= amount
    }
}

struct Basic(i64);
struct Open(bool);

impl Claim for Basic {
    fn limit(&self) -> Option<i64> {
        Some(self.0)
    }
}

impl Claim for Open {
    fn limit(&self) -> Option<i64> {
        self.0.then_some(500)
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum State {
    Filed,
    Checked,
    Paid,
    Refused,
}

fn main() {
    let claims: Vec<Box<dyn Claim>> =
        (0..100i64).map(|i| if i % 3 == 0 { Box::new(Open(i % 2 == 0)) as _ } else { Box::new(Basic(i * 7)) as _ }).collect();
    let mut states: HashMap<State, i64> = HashMap::new();
    let mut x = 3i64;
    for _ in 0..1000000 {
        x = x * 48271 % 2147483647;
        let mut state = State::Filed;
        let amount = x % 700;
        while state != State::Paid && state != State::Refused {
            state = match state {
                State::Filed => {
                    if amount > 0 { State::Checked } else { State::Refused }
                }
                State::Checked => {
                    if claims[(x % 100) as usize].covers(amount) { State::Paid } else { State::Refused }
                }
                other => other,
            };
        }
        *states.entry(state).or_insert(0) += 1;
    }
    println!("{} {} {}", states[&State::Paid], states[&State::Refused], states.len());
}
