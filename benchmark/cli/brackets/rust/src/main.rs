fn checked(line: &str) -> usize {
    let mut stack = Vec::new();
    for (at, letter) in line.chars().enumerate() {
        if let Some(open) = "([{".find(letter) {
            stack.push(open);
        } else if let Some(close) = ")]}".find(letter) {
            if stack.pop() != Some(close) {
                return at + 1;
            }
        }
    }
    stack.len() * 100
}

fn main() {
    let kinds = ['(', '[', '{', ')', ']', '}', 'a', 'b'];
    let mut x = 17usize;
    let mut sum = 0;
    for _ in 0..3000 {
        let mut line = String::new();
        let mut open = 0;
        for _ in 0..40 {
            x = x * 48271 % 2147483647;
            line.push(kinds[if open > 0 && x % 3 == 0 { 3 + x % 5 } else { x % 8 }]);
            open += x % 2;
        }
        sum += checked(&line);
    }
    println!("{sum}");
}
