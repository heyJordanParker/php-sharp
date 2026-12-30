use std::collections::VecDeque;

#[derive(Clone)]
struct State {
    turn: usize,
    values: Vec<i64>,
    note: String,
}

fn main() {
    let mut state = State { turn: 0, values: vec![1, 2, 3, 4, 5, 6, 7, 8], note: "start".to_owned() };
    let mut history = VecDeque::from([state.clone()]);
    let mut sum = 0i64;
    for i in 0..60000usize {
        let mut values = state.values.clone();
        let at = i % values.len();
        values[at] = (values[i % 8] * 31 + i as i64) % 1009;
        let note = if i % 100 == 0 { format!("turn {i}") } else { state.note.clone() };
        state = State { turn: state.turn + 1, values, note };
        history.push_back(state.clone());
        if history.len() > 50 {
            let old = history.pop_front().unwrap();
            sum = (sum + old.values[i % 8] * old.note.len() as i64 + old.turn as i64) % 1000003;
        }
    }
    println!("{sum} {} {}", state.note, history.len());
}
