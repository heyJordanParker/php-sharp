use std::ops::{Add, Mul};

#[derive(Clone, Copy)]
struct Fraction {
    over: i64,
    under: i64,
}

impl Fraction {
    fn of(over: i64, under: i64) -> Self {
        let (mut one, mut two) = (over.abs(), under);
        while two != 0 {
            (one, two) = (two, one % two);
        }
        let by = if one == 0 { 1 } else { one };
        Self { over: over / by, under: under / by }
    }

    fn is_below(self, other: Self) -> bool {
        self.over * other.under < other.over * self.under
    }
}

impl Add for Fraction {
    type Output = Self;
    fn add(self, other: Self) -> Self {
        Self::of(self.over * other.under + other.over * self.under, self.under * other.under)
    }
}

impl Mul for Fraction {
    type Output = Self;
    fn mul(self, other: Self) -> Self {
        Self::of(self.over * other.over, self.under * other.under)
    }
}

fn main() {
    let mut sum = Fraction::of(0, 1);
    let mut below = 0;
    for _ in 0..3000 {
        sum = Fraction::of(0, 1);
        for i in 1..20 {
            let part = Fraction::of(1, i % 9 + 1) * Fraction::of(i % 5 + 1, 12);
            below += i64::from(part.is_below(sum));
            sum = sum + part;
        }
    }
    println!("{}/{} {below}", sum.over, sum.under);
}
