fn parsed(text: &str) -> i64 {
    let (clock, milliseconds) = text.split_once(',').unwrap();
    let parts: Vec<&str> = clock.split(':').collect();
    let number = |at: usize| parts[at].parse::<i64>().unwrap();
    ((number(0) * 60 + number(1)) * 60 + number(2)) * 1000 + milliseconds.parse::<i64>().unwrap()
}

fn shown(time: i64) -> String {
    format!("{:02}:{:02}:{:02},{:03}", time / 3600000, time / 60000 % 60, time / 1000 % 60, time % 1000)
}

fn main() {
    let mut lines = Vec::new();
    for at in 0..6000 {
        let start = at * 2310;
        lines.push(format!("{} --> {}", shown(start), shown(start + 1700 + at % 500)));
    }
    let (mut sum, mut longest) = (0i64, 0);
    for line in &lines {
        let (from, to) = line.split_once(" --> ").unwrap();
        let (start, end) = (parsed(from) + 1500, parsed(to) + 1500);
        longest = longest.max(end - start);
        sum = (sum * 31 + shown(start).len() as i64 + start % 977 + end % 991) % 1000003;
    }
    println!("{} {} {}", sum, longest, lines[lines.len() - 1]);
}
