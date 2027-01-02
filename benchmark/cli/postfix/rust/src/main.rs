fn worth(text: &str) -> f64 {
    let mut stack: Vec<f64> = Vec::new();
    for token in text.split(' ') {
        if let Ok(number) = token.parse::<i64>() {
            stack.push(number as f64);
            continue;
        }
        let right = stack.pop().unwrap();
        let left = stack.pop().unwrap();
        stack.push(match token {
            "+" => left + right,
            "-" => left - right,
            "*" => left * right,
            _ => left / right,
        });
    }
    stack[0]
}

fn main() {
    let mut sum = 0.0;
    for at in 1..6000 {
        sum += worth(&format!("{at} 3 + 2 * {} / 7 -", at % 17 + 1));
        sum -= worth(&format!("{} {} 4 * +", at % 9, at % 5));
    }
    println!("{}", (sum * 10000.0).round() / 10000.0);
}
