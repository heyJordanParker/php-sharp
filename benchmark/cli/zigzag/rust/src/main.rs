fn zigzag(text: &str, count: usize) -> String {
    let mut rows = vec![String::new(); count];
    let (mut row, mut step) = (0i64, 1);
    for letter in text.chars() {
        rows[row as usize].push(letter);
        if row == 0 {
            step = 1;
        } else if row as usize == count - 1 {
            step = -1;
        }
        row += step;
    }
    rows.concat()
}

fn main() {
    let mut length = 0;
    let mut last = String::new();
    for turn in 0..4000 {
        last = zigzag(&format!("the text number {turn} goes up and down the rows"), turn % 5 + 2);
        length += last.chars().count();
    }
    println!("{length} {last}");
}
