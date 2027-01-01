use std::collections::HashMap;
use std::collections::HashSet;

struct Graph {
    names: Vec<String>,
    needs: HashMap<String, Vec<String>>,
}

impl Graph {
    fn visit(&self, name: &str, met: &mut HashSet<String>, order: &mut Vec<String>) {
        if !met.insert(name.to_string()) {
            return;
        }
        for other in &self.needs[name] {
            self.visit(other, met, order);
        }
        order.push(name.to_string());
    }

    fn ordered(&self) -> Vec<String> {
        let (mut met, mut order) = (HashSet::new(), Vec::new());
        for name in &self.names {
            self.visit(name, &mut met, &mut order);
        }
        order
    }
}

fn main() {
    let mut sum = 0;
    let mut last = String::new();
    for turn in 0..60 {
        let mut graph = Graph { names: Vec::new(), needs: HashMap::new() };
        let mut x = turn + 5i64;
        for i in 0..150i64 {
            let needs = (0..i % 4)
                .map(|_| {
                    x = x * 48271 % 2147483647;
                    format!("node{}", x % i)
                })
                .collect();
            graph.names.push(format!("node{i}"));
            graph.needs.insert(format!("node{i}"), needs);
        }
        let order = graph.ordered();
        last = order[order.len() - 1].clone();
        let place = order.iter().position(|name| *name == format!("node{}", turn + 80)).unwrap_or(0);
        sum = (sum * 31 + order.len() as i64 + place as i64) % 1000003;
    }
    println!("{sum} {last}");
}
