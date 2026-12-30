fn main() {
    let mut state = 88172645463325252i64;
    let (mut ones, mut folded) = (0i64, 0i64);
    for _ in 0..5_000_000 {
        state ^= state << 13;
        state ^= (state >> 7) & 144115188075855871;
        state ^= state << 17;
        let mut word = state & 65535;
        while word != 0 {
            word &= word - 1;
            ones += 1;
        }
        folded ^= state >> 11;
    }
    println!("{ones} {folded}");
}
