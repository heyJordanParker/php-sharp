use std::collections::HashMap;

struct Player {
    name: String,
    team: String,
    points: i64,
    rank: Option<i64>,
}

fn main() {
    let mut players = Vec::new();
    let mut x = 11i64;
    for _ in 0..30000 {
        x = x * 48271 % 2147483647;
        players.push(Player {
            name: format!("p{}", x % 100000),
            team: format!("team {}", x % 40),
            points: x % 500,
            rank: if x % 3 == 0 { None } else { Some(x % 1000) },
        });
    }
    let mut ordered: Vec<&Player> = players.iter().collect();
    ordered.sort_by(|a, b| b.points.cmp(&a.points).then_with(|| a.name.cmp(&b.name)));
    let mut sum = 0i64;
    for (i, player) in ordered.iter().enumerate() {
        sum = (sum * 31 + player.points * i as i64 + player.rank.unwrap_or(7)) % 1_000_000_007;
    }
    let mut order: Vec<&str> = Vec::new();
    let mut teams: HashMap<&str, Vec<&Player>> = HashMap::new();
    for player in &players {
        teams
            .entry(&player.team)
            .or_insert_with(|| {
                order.push(&player.team);
                Vec::new()
            })
            .push(player);
    }
    let (mut best, mut most) = ("", -1);
    for team in order {
        let total: i64 = teams[team].iter().map(|player| player.points).sum();
        if total > most {
            most = total;
            best = team;
        }
    }
    let by_name: HashMap<&str, &Player> = players.iter().map(|player| (player.name.as_str(), player)).collect();
    println!("{sum} {best} {most} {} {}", by_name.len(), ordered[0].name);
}
