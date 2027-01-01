struct Link {
    value: i64,
    next: Option<Box<Link>>,
}

fn main() {
    let mut total = 0;
    for _ in 0..30 {
        let mut first: Option<Box<Link>> = None;
        for index in 0..100000 {
            first = Some(Box::new(Link { value: index, next: first }));
        }
        let mut back: Option<Box<Link>> = None;
        while let Some(mut link) = first {
            first = link.next.take();
            link.next = back;
            back = Some(link);
        }
        let mut at = &back;
        while let Some(link) = at {
            total = (total * 3 + link.value) % 1000003;
            at = &link.next;
        }
        while let Some(mut link) = back {
            back = link.next.take();
        }
    }
    println!("{total}");
}
