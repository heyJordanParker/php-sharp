fn main() {
    let (mut best, mut longest) = (0, 0);
    for start in 1..200000i64 {
        let mut value = start;
        let mut steps = 0;
        while value != 1 {
            value = if value % 2 == 0 { value / 2 } else { value * 3 + 1 };
            steps += 1;
        }
        if steps > longest {
            longest = steps;
            best = start;
        }
    }
    println!("{best} {longest}");
}
