fn grouped(text: &str) -> String {
    let (whole, part) = text.split_once('.').map_or((text, None), |(whole, part)| (whole, Some(part)));
    let mut grouped = String::new();
    for (at, digit) in whole.chars().enumerate() {
        if at > 0 && (whole.len() - at) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    match part {
        Some(part) => format!("{grouped}.{part}"),
        None => grouped,
    }
}

fn main() {
    let mut sum = 0.0f64;
    for i in 0..300000 {
        let at = f64::from(i) * 0.001;
        sum += at.sin() * (at * 0.5).cos() + at.sqrt() - (at / 3.0).floor();
        sum += at.max(5.0) - at.min(7.0) + (at - 100.0).abs() * 0.001;
    }
    let mut text = 0;
    for i in 0..40000 {
        text += grouped(&format!("{:.2}", f64::from(i) * 1.37)).len();
        text += grouped(&i.to_string()).len() + format!("{i:x}").len();
        text += usize::from((f64::from(i) * 0.77 * 10.0).round() / 10.0 > 100.0);
    }
    println!("{sum:.5} {text}");
}
