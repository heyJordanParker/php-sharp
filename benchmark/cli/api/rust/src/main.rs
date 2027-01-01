use std::collections::BTreeMap;
use std::collections::HashMap;

use serde::Deserialize;
use serde::Serialize;

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Role {
    Admin,
    Member,
    Guest,
}

#[derive(Serialize, Deserialize)]
struct User {
    id: i64,
    name: String,
    email: Option<String>,
    role: Role,
    tags: Vec<String>,
}

#[derive(Serialize)]
struct Page<'a> {
    total: usize,
    users: Vec<&'a User>,
    tags: HashMap<&'a str, i64>,
}

#[derive(Default)]
struct Users {
    order: Vec<i64>,
    users: HashMap<i64, User>,
}

impl Users {
    fn create(&mut self, body: &str) -> String {
        match serde_json::from_str::<User>(body) {
            Ok(user) => {
                let answer = serde_json::to_string(&user).unwrap();
                let id = user.id;
                if self.users.insert(id, user).is_none() {
                    self.order.push(id);
                }
                answer
            }
            Err(error) => serde_json::to_string(&BTreeMap::from([("error", error.to_string())])).unwrap(),
        }
    }

    fn page(&self, role: Role, from: usize, count: usize) -> String {
        let found: Vec<&User> = self.order.iter().map(|id| &self.users[id]).filter(|user| user.role == role).collect();
        let mut tags = HashMap::new();
        for user in &found {
            for tag in &user.tags {
                *tags.entry(tag.as_str()).or_insert(0) += 1;
            }
        }
        let total = found.len();
        let users = found.into_iter().skip(from).take(count).collect();
        serde_json::to_string(&Page { total, users, tags }).unwrap()
    }
}

fn body(id: i64) -> String {
    let role = match id {
        id if id % 11 == 0 => "owner",
        id if id % 5 == 0 => "admin",
        id if id % 3 == 0 => "guest",
        _ => "member",
    };
    let email = if id % 4 == 0 { "null".to_owned() } else { format!("\"user{id}@site.test\"") };
    let tags = if id % 2 == 0 { format!("[\"new\", \"t{}\"]", id % 7) } else { format!("[\"t{}\"]", id % 7) };
    format!(
        "{{\"id\": {id}, \"name\": \"User\\n{id}\", \"email\": {email}, \"role\": \"{role}\", \"tags\": {tags}}}"
    )
}

fn main() {
    let mut users = Users::default();
    let (mut sent, mut refused) = (0, 0);
    for id in 1..=40000 {
        let answer = users.create(&body(id));
        if answer.starts_with("{\"error\"") {
            refused += 1;
        } else {
            sent += answer.len();
        }
    }
    println!("{sent} {refused}");
    for role in [Role::Admin, Role::Member, Role::Guest] {
        for from in (0..100).step_by(20) {
            sent += users.page(role, from, 20).len();
        }
    }
    println!("{sent}");
    println!("{}", &users.page(Role::Guest, 40, 2)[..180]);
}
