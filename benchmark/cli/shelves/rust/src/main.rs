use std::collections::HashMap;

#[derive(Default)]
struct Ordered<T> {
    places: HashMap<String, usize>,
    held: Vec<(String, T)>,
}

impl<T: Default> Ordered<T> {
    fn at(&mut self, key: String) -> &mut T {
        let next = self.held.len();
        let place = *self.places.entry(key.clone()).or_insert(next);
        if place == next {
            self.held.push((key, T::default()));
        }
        &mut self.held[place].1
    }
}

fn main() {
    let mut shelves: Ordered<Ordered<Vec<i64>>> = Ordered::default();
    let mut x = 5i64;
    for _ in 0..60000 {
        x = x * 48271 % 2147483647;
        shelves.at(format!("room {}", x % 40)).at(format!("shelf {}", x % 7)).push(x % 1000);
    }
    let mut sum = 0i64;
    for (room, held) in &shelves.held {
        for (shelf, books) in &held.held {
            sum = (sum * 31 + (books.len() * room.len()) as i64 + books.iter().sum::<i64>() + shelf.len() as i64)
                % 1000000007;
        }
    }
    println!("{} {sum}", shelves.held.len());
}
