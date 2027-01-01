use std::collections::HashMap;

struct Match<'a> {
    handler: &'a str,
    parameters: HashMap<&'a str, &'a str>,
}

#[derive(Default)]
struct Step {
    steps: HashMap<String, Step>,
    any: Option<Box<Step>>,
    name: String,
    handler: Option<String>,
}

impl Step {
    fn add(&mut self, parts: &[&str], handler: String) {
        let mut step = self;
        for part in parts {
            step = step.next(part);
        }
        step.handler = Some(handler);
    }

    fn next(&mut self, part: &str) -> &mut Step {
        if part.starts_with('{') {
            let any = self.any.get_or_insert_with(Default::default);
            any.name = part[1..part.len() - 1].to_string();
            return any;
        }
        self.steps.entry(part.to_string()).or_default()
    }

    fn find<'a>(&'a self, parts: &[&'a str]) -> Option<Match<'a>> {
        let mut step = self;
        let mut parameters = HashMap::new();
        for part in parts {
            if let Some(next) = step.steps.get(*part) {
                step = next;
            } else if let Some(any) = &step.any {
                parameters.insert(any.name.as_str(), *part);
                step = any;
            } else {
                return None;
            }
        }
        step.handler.as_ref().map(|handler| Match { handler, parameters })
    }
}

#[derive(Default)]
struct Router {
    methods: HashMap<String, Step>,
}

impl Router {
    fn add(&mut self, method: &str, path: &str, handler: String) {
        self.methods.entry(method.to_string()).or_default().add(&parts(path), handler);
    }

    fn find<'a>(&'a self, method: &str, path: &'a str) -> Option<Match<'a>> {
        self.methods.get(method)?.find(&parts(path))
    }
}

fn parts(path: &str) -> Vec<&str> {
    path.split('/').filter(|part| !part.is_empty()).collect()
}

fn main() {
    let mut router = Router::default();
    let names = ["users", "orders", "products", "invoices", "carts", "reviews", "teams", "projects"];
    for name in names {
        router.add("GET", &format!("/{name}"), format!("{name}.list"));
        router.add("POST", &format!("/{name}"), format!("{name}.create"));
        router.add("GET", &format!("/{name}/{{id}}"), format!("{name}.show"));
        router.add("PUT", &format!("/{name}/{{id}}"), format!("{name}.update"));
        router.add("GET", &format!("/{name}/{{id}}/comments/{{comment}}"), format!("{name}.comment"));
        router.add("GET", &format!("/{name}/{{id}}/files/{{file}}/versions/{{version}}"), format!("{name}.version"));
    }
    let mut hits: HashMap<String, i64> = HashMap::new();
    let mut missing = 0;
    let mut length = 0;
    for index in 0..200000 {
        let name = names[index % names.len()];
        let path = match index % 5 {
            0 => format!("/{name}"),
            1 => format!("/{name}/{index}"),
            2 => format!("/{name}/{index}/comments/{}", index % 100),
            3 => format!("/{name}/{index}/files/report-{}/versions/{}", index % 30, index % 7),
            _ => format!("/{name}/{index}/nothing"),
        };
        match router.find(if index % 11 == 0 { "POST" } else { "GET" }, &path) {
            Some(found) => {
                *hits.entry(found.handler.to_string()).or_insert(0) += 1;
                for (name, value) in &found.parameters {
                    length += name.len() * value.len();
                }
            }
            None => missing += 1,
        }
    }
    println!("{missing} missing, {length} long");
    let mut sorted: Vec<_> = hits.into_iter().collect();
    sorted.sort();
    for (handler, count) in sorted {
        println!("{handler}: {count}");
    }
}
