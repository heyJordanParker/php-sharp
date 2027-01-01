struct Route {
    name: String,
    parts: Vec<String>,
}

impl Route {
    fn new(name: &str, path: &str) -> Self {
        Route { name: name.to_string(), parts: path.split('/').map(str::to_string).collect() }
    }

    fn matched<'path>(&self, parts: &[&'path str]) -> Option<Vec<&'path str>> {
        if parts.len() != self.parts.len() {
            return None;
        }
        let mut held = Vec::new();
        for (own, part) in self.parts.iter().zip(parts) {
            if own.starts_with('{') {
                held.push(*part);
            } else if own != part {
                return None;
            }
        }
        Some(held)
    }
}

fn handled(routes: &[Route], path: &str) -> Option<String> {
    let parts: Vec<&str> = path.split('/').collect();
    for route in routes {
        if let Some(held) = route.matched(&parts) {
            return Some(format!("{}:{}", route.name, held.join("-")));
        }
    }
    None
}

fn main() {
    let routes = [
        Route::new("home", "/"),
        Route::new("users", "/users"),
        Route::new("user", "/users/{id}"),
        Route::new("post", "/users/{id}/posts/{post}"),
        Route::new("files", "/files/{name}"),
        Route::new("about", "/about/team"),
    ];
    let mut x = 73i64;
    let mut sum = 0;
    for _ in 0..15000 {
        x = x * 48271 % 2147483647;
        let path = match x % 5 {
            0 => "/about/team".to_string(),
            1 => format!("/users/{}", x % 1000),
            2 => format!("/users/{}/posts/{}", x % 1000, x % 77),
            3 => format!("/files/report-{}.txt", x % 9),
            _ => "/missing/page".to_string(),
        };
        sum = (sum * 31 + handled(&routes, &path).map_or(4, |found| found.len() as i64)) % 1000003;
    }
    println!("{sum}");
}
