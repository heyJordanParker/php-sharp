fn table(rows: &[Vec<String>]) -> Vec<String> {
    let mut widths: Vec<usize> = Vec::new();
    for row in rows {
        for (at, cell) in row.iter().enumerate() {
            if at == widths.len() {
                widths.push(0);
            }
            widths[at] = widths[at].max(cell.chars().count());
        }
    }
    let mut lines = Vec::new();
    for row in rows {
        let mut line = String::from("|");
        for (at, cell) in row.iter().enumerate() {
            let width = widths[at];
            line += &if at == 0 { format!(" {cell:<width$} |") } else { format!(" {cell:>width$} |") };
        }
        lines.push(line);
    }
    let rules: Vec<String> = widths.iter().map(|width| "-".repeat(width + 2)).collect();
    lines.insert(1, format!("|{}|", rules.join("|")));
    lines
}

fn main() {
    let mut length = 0;
    let mut last = String::new();
    for round in 0..150 {
        let mut rows: Vec<Vec<String>> = vec![["name", "count", "price", "total"].map(String::from).to_vec()];
        for at in 0..30 {
            let count = (at * 31 + round) % 90;
            let price = (at * 977 + round * 13) % 5000;
            rows.push(vec![
                format!("article {}", at * round % 1000),
                count.to_string(),
                price.to_string(),
                (count * price).to_string(),
            ]);
        }
        for line in table(&rows) {
            length += line.chars().count();
            last = line;
        }
    }
    println!("{length} {last}");
}
