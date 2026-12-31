use std::collections::BTreeMap;
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct Seat {
    row: i64,
    number: i64,
}

fn main() {
    let mut free = BTreeSet::new();
    for row in 0..60 {
        for number in 0..40 {
            free.insert(Seat { row, number });
        }
    }
    let mut sold: BTreeMap<i64, String> = BTreeMap::new();
    let mut seed = 8i64;
    let mut refused = 0;
    for order in 0..40000 {
        seed = seed * 16807 % 2147483647;
        let wanted = Seat { row: seed % 60, number: seed / 64 % 40 };
        if seed % 3 == 0 {
            let earlier = sold.range(..=seed % 40000).next_back().map(|(order, _)| *order);
            if let Some(earlier) = earlier {
                sold.remove(&earlier);
                free.insert(wanted);
            }
        } else if let Some(seat) = free.range(wanted..).next().copied() {
            free.remove(&seat);
            sold.insert(order, format!("{}/{}", seat.row, seat.number));
        } else {
            refused += 1;
        }
    }
    println!("{} free, {} sold, {refused} refused", free.len(), sold.len());
    let seats: Vec<String> = free.iter().take(4).map(|seat| format!("{}/{}", seat.row, seat.number)).collect();
    println!("{}", seats.join(" "));
    let places: Vec<&str> = sold.values().take(4).map(String::as_str).collect();
    println!("{}", places.join(" "));
}
