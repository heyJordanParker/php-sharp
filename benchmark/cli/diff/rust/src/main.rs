use std::fmt;

enum Change {
    Kept(String),
    Added(String),
    Removed(String),
}

impl fmt::Display for Change {
    fn fmt(&self, to: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Change::Kept(line) => write!(to, "  {line}"),
            Change::Added(line) => write!(to, "+ {line}"),
            Change::Removed(line) => write!(to, "- {line}"),
        }
    }
}

struct Diff {
    old: Vec<String>,
    current: Vec<String>,
}

impl Diff {
    fn changes(&self) -> Vec<Change> {
        let common = self.common();
        let mut changes = Vec::new();
        let (mut row, mut column) = (0, 0);
        while row < self.old.len() && column < self.current.len() {
            if self.old[row] == self.current[column] {
                changes.push(Change::Kept(self.old[row].clone()));
                row += 1;
                column += 1;
            } else if common[row + 1][column] >= common[row][column + 1] {
                changes.push(Change::Removed(self.old[row].clone()));
                row += 1;
            } else {
                changes.push(Change::Added(self.current[column].clone()));
                column += 1;
            }
        }
        changes.extend(self.old[row..].iter().cloned().map(Change::Removed));
        changes.extend(self.current[column..].iter().cloned().map(Change::Added));
        changes
    }

    fn common(&self) -> Vec<Vec<i64>> {
        let mut common = vec![vec![0; self.current.len() + 1]; self.old.len() + 1];
        for row in (0..self.old.len()).rev() {
            for column in (0..self.current.len()).rev() {
                common[row][column] = if self.old[row] == self.current[column] {
                    common[row + 1][column + 1] + 1
                } else {
                    common[row + 1][column].max(common[row][column + 1])
                };
            }
        }
        common
    }
}

fn text(lines: i64, skip: i64) -> Vec<String> {
    let mut written = Vec::new();
    let mut seed = 17i64;
    for line in 0..lines {
        seed = seed * 16807 % 2147483647;
        if line % skip != 0 {
            written.push(format!("line {} of the {} file", seed % 700, seed % 13));
        }
    }
    written
}

fn main() {
    let changes = Diff { old: text(3000, 7), current: text(3000, 11) }.changes();
    let (mut added, mut removed) = (0, 0);
    for change in &changes {
        match change {
            Change::Added(line) => added += line.len(),
            Change::Removed(line) => removed += line.len(),
            Change::Kept(_) => {}
        }
    }
    println!("{} {added} {removed}", changes.len());
    for change in changes.iter().take(12) {
        println!("{change}");
    }
}
