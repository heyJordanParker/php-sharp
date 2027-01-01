enum Kind {
    Percent,
    Fixed,
    Cheapest,
}

struct Coupon {
    kind: Kind,
    worth: i64,
    least: Option<i64>,
}

struct Basket {
    prices: Vec<i64>,
}

impl Basket {
    fn total(&self) -> i64 {
        self.prices.iter().sum()
    }

    fn cheapest(&self) -> i64 {
        self.prices.iter().copied().min().unwrap_or(0)
    }
}

fn paid(basket: &Basket, coupons: &[Coupon]) -> i64 {
    let mut best = basket.total();
    for coupon in coupons {
        if coupon.least.is_some_and(|least| basket.total() < least) {
            continue;
        }
        let price = match coupon.kind {
            Kind::Percent => basket.total() * (100 - coupon.worth) / 100,
            Kind::Fixed => (basket.total() - coupon.worth).max(0),
            Kind::Cheapest => basket.total() - basket.cheapest(),
        };
        best = best.min(price);
    }
    best
}

fn main() {
    let coupons = [
        Coupon { kind: Kind::Percent, worth: 10, least: None },
        Coupon { kind: Kind::Fixed, worth: 700, least: Some(4000) },
        Coupon { kind: Kind::Cheapest, worth: 0, least: Some(2500) },
        Coupon { kind: Kind::Percent, worth: 25, least: Some(9000) },
    ];
    let (mut x, mut sum) = (9i64, 0);
    for _ in 0..20000 {
        let mut prices = Vec::new();
        x = x * 48271 % 2147483647;
        for _ in 0..=x % 6 {
            x = x * 48271 % 2147483647;
            prices.push(x % 3000 + 100);
        }
        sum += paid(&Basket { prices }, &coupons);
    }
    println!("{sum}");
}
