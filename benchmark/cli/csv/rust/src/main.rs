struct Row {
    city: String,
    product: String,
    units: i64,
    price: f64,
}

impl Row {
    fn total(&self) -> f64 {
        self.units as f64 * self.price
    }
}

fn fields(line: &str) -> Vec<String> {
    let mut fields = Vec::new();
    let mut field = String::new();
    let mut is_quoted = false;
    let mut signs = line.chars().peekable();
    while let Some(sign) = signs.next() {
        if is_quoted {
            if sign != '"' {
                field.push(sign);
            } else if signs.peek() == Some(&'"') {
                field.push(sign);
                signs.next();
            } else {
                is_quoted = false;
            }
        } else if sign == '"' {
            is_quoted = true;
        } else if sign == ',' {
            fields.push(std::mem::take(&mut field));
        } else {
            field.push(sign);
        }
    }
    fields.push(field);
    fields
}

fn rows(source: &str) -> Vec<Row> {
    let mut rows = Vec::new();
    for line in source.split('\n').skip(1).filter(|line| !line.is_empty()) {
        let fields = fields(line);
        let (Ok(units), Ok(price)) = (fields[2].parse(), fields[3].parse()) else {
            continue;
        };
        rows.push(Row { city: fields[0].clone(), product: fields[1].clone(), units, price });
    }
    rows
}

fn source(lines: usize) -> String {
    let cities = ["Sofia", "Varna", "\"Plovdiv, old town\"", "Ruse", "\"The \"\"Black\"\" Sea\""];
    let products = ["lamp", "\"desk, oak\"", "chair", "shelf"];
    let mut text = String::from("city,product,units,price\n");
    let mut seed = 7usize;
    for _ in 0..lines {
        seed = seed * 16807 % 2147483647;
        let (units, price) = (seed % 9 + 1, seed % 5000);
        text += &format!("{},{},{units},{price}.{}\n", cities[seed % 5], products[seed % 4], 10 + seed % 90);
    }
    text
}

fn main() {
    let rows = rows(&source(60000));
    let mut order: Vec<&str> = Vec::new();
    let mut by_city: std::collections::HashMap<&str, Vec<&Row>> = std::collections::HashMap::new();
    for row in &rows {
        by_city
            .entry(&row.city)
            .or_insert_with(|| {
                order.push(&row.city);
                Vec::new()
            })
            .push(row);
    }
    for city in order {
        let sold = &by_city[city];
        let total: f64 = sold.iter().map(|row| row.total()).sum();
        let units: i64 = sold.iter().map(|row| row.units).sum();
        let mut best = sold[0];
        for row in sold {
            if row.total() > best.total() {
                best = row;
            }
        }
        println!("{city}: {} {units} {} {}", sold.len(), total.round(), best.product);
    }
}
