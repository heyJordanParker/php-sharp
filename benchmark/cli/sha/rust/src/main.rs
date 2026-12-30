fn rotated(x: i64, by: i64) -> i64 {
    (x >> by | x << (32 - by)) & 0xffffffff
}

fn compressed(state: &[i64], words: &[i64], keys: &[i64]) -> Vec<i64> {
    let mut schedule = words.to_vec();
    for i in 16..64 {
        let (a, b) = (schedule[i - 15], schedule[i - 2]);
        let first = rotated(a, 7) ^ rotated(a, 18) ^ (a >> 3);
        let second = rotated(b, 17) ^ rotated(b, 19) ^ (b >> 10);
        schedule.push((schedule[i - 16] + first + schedule[i - 7] + second) & 0xffffffff);
    }
    let (mut a, mut b, mut c, mut d) = (state[0], state[1], state[2], state[3]);
    let (mut e, mut f, mut g, mut h) = (state[4], state[5], state[6], state[7]);
    for i in 0..64 {
        let high = rotated(e, 6) ^ rotated(e, 11) ^ rotated(e, 25);
        let choice = (e & f) ^ ((e ^ 0xffffffff) & g);
        let one = (h + high + choice + keys[i] + schedule[i]) & 0xffffffff;
        let low = rotated(a, 2) ^ rotated(a, 13) ^ rotated(a, 22);
        let most = (a & b) ^ (a & c) ^ (b & c);
        let two = (low + most) & 0xffffffff;
        h = g;
        g = f;
        f = e;
        e = (d + one) & 0xffffffff;
        d = c;
        c = b;
        b = a;
        a = (one + two) & 0xffffffff;
    }

    [a, b, c, d, e, f, g, h].iter().zip(state).map(|(new, old)| (old + new) & 0xffffffff).collect()
}

fn main() {
    let mut keys = Vec::new();
    let mut x = 1116352408i64;
    for _ in 0..64 {
        keys.push(x);
        x = (x * 1664525 + 1013904223) & 0xffffffff;
    }
    let mut state =
        vec![1779033703, 3144134277, 1013904242, 2773480762, 1359893119, 2600822924, 528734635, 1541459225];
    for block in 0..100_000i64 {
        let words: Vec<i64> = (0..16).map(|i| (block * 2654435761 + i) & 0xffffffff).collect();
        state = compressed(&state, &words, &keys);
    }
    println!("{} {}", state[0], state[7]);
}
