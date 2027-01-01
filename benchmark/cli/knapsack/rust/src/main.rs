#[derive(Clone)]
struct Item {
    name: String,
    weight: usize,
    worth: i64,
}

struct Packer {
    items: Vec<Item>,
    room: usize,
}

impl Packer {
    fn chosen(&self) -> Vec<&Item> {
        let mut best = vec![vec![0; self.room + 1]];
        for item in &self.items {
            let before = best.last().unwrap();
            let mut row = Vec::new();
            for room in 0..=self.room {
                let without = before[room];
                if item.weight > room {
                    row.push(without);
                    continue;
                }
                row.push(without.max(before[room - item.weight] + item.worth));
            }
            best.push(row);
        }
        self.traced(&best)
    }

    fn traced(&self, best: &[Vec<i64>]) -> Vec<&Item> {
        let mut chosen = Vec::new();
        let mut room = self.room;
        for index in (1..=self.items.len()).rev() {
            if best[index][room] != best[index - 1][room] {
                let item = &self.items[index - 1];
                chosen.push(item);
                room -= item.weight;
            }
        }
        chosen.reverse();
        chosen
    }
}

fn main() {
    let mut items = Vec::new();
    let mut seed = 11i64;
    for index in 0..300 {
        seed = seed * 16807 % 2147483647;
        let (weight, worth) = ((seed % 90 + 5) as usize, seed / 128 % 500 + 1);
        items.push(Item { name: format!("item {index}"), weight, worth });
    }
    let packer = Packer { items, room: 5000 };
    let chosen = packer.chosen();
    println!("{} items", chosen.len());
    println!("{} of 5000", chosen.iter().map(|item| item.weight).sum::<usize>());
    println!("{}", chosen.iter().map(|item| item.worth).sum::<i64>());
    println!("{}", chosen.iter().take(5).map(|item| item.name.as_str()).collect::<Vec<_>>().join(", "));
}
