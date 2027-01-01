fn main() {
    let mut lines = Vec::new();
    let mut x = 31i64;
    for _ in 0..20000 {
        x = x * 48271 % 2147483647;
        let name = ["Ada", "Grace", "Alan", "Edsger"][(x % 4) as usize];
        let site = ["Example.com", "mail.Example.org", "nowhere", "a.b"][(x / 5 % 4) as usize];
        lines.push(format!("  {name}.{}{}{site} ", x % 1000, if x % 11 == 0 { " " } else { "@" }));
    }
    let mut sites: Vec<(String, i64)> = Vec::new();
    let (mut wrong, mut length) = (0, 0);
    for line in &lines {
        let mail = line.trim().to_lowercase();
        let Some(at) = mail.find('@').filter(|_| !mail.contains(' ')) else {
            wrong += 1;
            continue;
        };
        let site = &mail[at + 1..];
        let user = mail[..at].replace('.', "-");
        if !site.contains('.') || site.starts_with("a.") {
            wrong += 1;
            continue;
        }
        match sites.iter_mut().find(|(held, _)| held == site) {
            Some((_, count)) => *count += 1,
            None => sites.push((site.to_string(), 1)),
        }
        length += user.len() + if user.ends_with('7') { 100 } else { 0 };
    }
    for (site, count) in &sites {
        println!("{site:<20}{count}");
    }
    println!("{wrong} {length}");
}
