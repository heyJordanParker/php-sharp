struct Item {
    id: i64,
    name: String,
    price: i64,
}

fn page<'items>(items: &'items [&'items Item], number: usize, size: usize) -> &'items [&'items Item] {
    let from = (number - 1) * size;
    &items[from..(from + size).min(items.len())]
}

fn main() {
    let items: Vec<Item> = (0..500)
        .map(|at| Item { id: at, name: format!("item {}", at * 37 % 500), price: at * 91 % 1000 })
        .collect();
    let mut sum = 0;
    let mut last = String::new();
    for round in 0..40 {
        let mut found: Vec<&Item> =
            items.iter().filter(|item| item.price > round * 10 && item.name.contains('1')).collect();
        found.sort_by_key(|item| item.price);
        let mut number = 1;
        while (number - 1) * 20 < found.len() {
            let page = page(&found, number, 20);
            sum += page.iter().map(|item| item.price).sum::<i64>() + (page.len() * number) as i64;
            last = page.iter().map(|item| format!("{}:{}", item.id, item.name)).collect::<Vec<_>>().join(",");
            number += 1;
        }
    }
    println!("{sum} {last}");
}
