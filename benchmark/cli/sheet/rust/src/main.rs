use std::collections::HashMap;

enum Formula {
    Number(f64),
    Reference(String),
    Sum(Vec<Formula>),
    Product(Box<Formula>, Box<Formula>),
    Largest(Vec<Formula>),
}

#[derive(Default)]
struct Sheet {
    cells: HashMap<String, Formula>,
    known: HashMap<String, f64>,
    worked: usize,
}

impl Sheet {
    fn set(&mut self, cell: String, formula: Formula) {
        self.cells.insert(cell, formula);
        self.known.clear();
    }

    fn value(&mut self, cell: &str) -> f64 {
        value(&self.cells, &mut self.known, &mut self.worked, cell)
    }
}

type Known = HashMap<String, f64>;

fn value(cells: &HashMap<String, Formula>, known: &mut Known, worked: &mut usize, cell: &str) -> f64 {
    if let Some(known) = known.get(cell) {
        return *known;
    }
    let found = cells.get(cell).map_or(0.0, |formula| result(cells, known, worked, formula));
    known.insert(cell.to_owned(), found);
    *worked += 1;
    found
}

fn result(cells: &HashMap<String, Formula>, known: &mut Known, worked: &mut usize, formula: &Formula) -> f64 {
    match formula {
        Formula::Number(number) => *number,
        Formula::Reference(cell) => value(cells, known, worked, cell),
        Formula::Sum(parts) => parts.iter().map(|part| result(cells, known, worked, part)).fold(0.0, |sum, part| sum + part),
        Formula::Product(left, right) => result(cells, known, worked, left) * result(cells, known, worked, right),
        Formula::Largest(parts) => {
            let mut largest = result(cells, known, worked, &parts[0]);
            for part in parts {
                largest = largest.max(result(cells, known, worked, part));
            }
            largest
        }
    }
}

fn filled(rows: usize) -> Sheet {
    let mut sheet = Sheet::default();
    let reference = |cell: String| Formula::Reference(cell);
    for row in 1..=rows {
        sheet.set(format!("A{row}"), Formula::Number((row * 37 % 100) as f64 / 4.0));
        let product = Formula::Product(Box::new(reference(format!("A{row}"))), Box::new(Formula::Number(1.21)));
        sheet.set(format!("B{row}"), product);
        let before = if row == 1 { Formula::Number(0.0) } else { reference(format!("C{}", row - 1)) };
        sheet.set(format!("C{row}"), Formula::Sum(vec![before, reference(format!("B{row}")), Formula::Number(-0.5)]));
        let parts =
            vec![reference(format!("A{row}")), reference(format!("B{}", row / 2 + 1)), Formula::Number(3.0)];
        sheet.set(format!("D{row}"), Formula::Largest(parts));
    }
    sheet
}

fn main() {
    let rows = 1000;
    let mut sheet = filled(rows);
    let mut total = 0.0;
    for change in 0..20 {
        sheet.set(format!("A{}", change * 41 % rows + 1), Formula::Number(change as f64));
        for row in 1..=rows {
            total += sheet.value(&format!("D{row}")) + sheet.value(&format!("C{row}"));
        }
    }
    println!("{total:.3} {}", sheet.worked);
    println!("{:.4} {:.4} {:.1}", sheet.value("C1000"), sheet.value("D500"), sheet.value("Z9"));
}
