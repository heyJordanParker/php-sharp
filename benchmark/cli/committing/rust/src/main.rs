use std::collections::HashMap;
use std::rc::Rc;

struct Commit {
    parent: Option<Rc<Commit>>,
    author: String,
}

fn main() {
    let mut commits: Vec<Rc<Commit>> = Vec::new();
    for at in 0..2500usize {
        let parent = if at == 0 { None } else { Some(commits[at - 1 - at % at.min(7)].clone()) };
        commits.push(Rc::new(Commit { parent, author: format!("author{}", at % 9) }));
    }
    let mut depth = 0;
    let mut counts: HashMap<&str, i64> = HashMap::new();
    for commit in &commits {
        let mut above = &commit.parent;
        let mut steps = 0;
        while let Some(parent) = above {
            if steps == 40 {
                break;
            }
            steps += 1;
            above = &parent.parent;
        }
        depth += steps;
        *counts.entry(&commit.author).or_insert(0) += 1;
    }
    let mut most: Vec<(&str, i64)> = counts.into_iter().collect();
    most.sort();
    let shown: Vec<String> = most.iter().map(|(author, count)| format!("{author}:{count}")).collect();
    println!("{} {}", depth, shown.join(" "));
}
