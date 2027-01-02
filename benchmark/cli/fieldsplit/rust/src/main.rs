fn cells(line: &str) -> Vec<String> {
    let mut cells = Vec::new();
    let mut cell = String::new();
    let mut is_quoted = false;
    for letter in line.chars() {
        if letter == '"' {
            is_quoted = !is_quoted;
        } else if letter == ',' && !is_quoted {
            cells.push(std::mem::take(&mut cell));
        } else {
            cell.push(letter);
        }
    }
    cells.push(cell);
    cells
}

fn main() {
    let (mut count, mut length) = (0, 0);
    let mut last = String::new();
    for at in 0..4000 {
        let line = format!("{},\"Name, the {}th\",{},\"a \"\"quoted\"\" one\",end", at, at % 31, at * 7 % 1000);
        for cell in cells(&line) {
            count += 1;
            length += cell.chars().count();
            last = cell;
        }
    }
    println!("{count} {length} {last}");
}
