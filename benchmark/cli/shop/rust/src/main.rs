use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;

struct Product {
    code: String,
    category: String,
    price: i64,
    stock: Cell<i64>,
}

struct OutOfStock {
    #[expect(dead_code)]
    code: String,
    left: i64,
}

impl Product {
    fn take(&self, quantity: i64) -> Result<i64, OutOfStock> {
        if quantity > self.stock.get() {
            return Err(OutOfStock { code: self.code.clone(), left: self.stock.get() });
        }
        self.stock.set(self.stock.get() - quantity);
        Ok(self.stock.get())
    }

    fn fill(&self, quantity: i64) {
        self.stock.set(self.stock.get() + quantity);
    }
}

struct Line {
    product: Rc<Product>,
    quantity: i64,
}

impl Line {
    fn total(&self) -> i64 {
        self.product.price * self.quantity
    }
}

struct Order {
    #[expect(dead_code)]
    id: i64,
    customer: String,
    lines: Vec<Line>,
}

impl Order {
    fn total(&self) -> i64 {
        self.lines.iter().map(Line::total).sum()
    }
}

trait Discount {
    fn off(&self, order: &Order) -> i64;
}

struct Percentage(i64);

impl Discount for Percentage {
    fn off(&self, order: &Order) -> i64 {
        (order.total() * self.0).div_euclid(100)
    }
}

struct ThirdFree(String);

impl Discount for ThirdFree {
    fn off(&self, order: &Order) -> i64 {
        order
            .lines
            .iter()
            .filter(|line| line.product.category == self.0)
            .map(|line| line.quantity.div_euclid(3) * line.product.price)
            .sum()
    }
}

struct Coupon {
    amount: i64,
    least: i64,
}

impl Discount for Coupon {
    fn off(&self, order: &Order) -> i64 {
        if order.total() >= self.least { self.amount } else { 0 }
    }
}

#[derive(Default)]
struct Shop {
    products: HashMap<String, Rc<Product>>,
    discounts: Vec<Box<dyn Discount>>,
    spent: HashMap<String, i64>,
    sold: HashMap<String, i64>,
    refused: i64,
}

impl Shop {
    fn offer(&mut self, product: Product) {
        self.products.insert(product.code.clone(), Rc::new(product));
    }

    fn order(&mut self, id: i64, customer: String, codes: &[String]) -> Order {
        let mut order = Order { id, customer, lines: Vec::new() };
        for (index, code) in codes.iter().enumerate() {
            let Some(product) = self.products.get(code) else {
                self.refused += 1;
                continue;
            };
            let quantity = (id + index as i64) % 5 + 1;
            match product.take(quantity) {
                Ok(_) => order.lines.push(Line { product: Rc::clone(product), quantity }),
                Err(error) => {
                    self.refused += 1;
                    product.fill(200 - error.left);
                }
            }
        }
        order
    }

    fn pay(&mut self, order: &Order) -> i64 {
        let off = self.discounts.iter().map(|discount| discount.off(order)).fold(0, i64::max);
        let paid = order.total() - off;
        *self.spent.entry(order.customer.clone()).or_default() += paid;
        for line in &order.lines {
            *self.sold.entry(line.product.category.clone()).or_default() += line.quantity;
        }
        paid
    }
}

fn main() {
    let mut shop = Shop::default();
    let categories = ["tea", "coffee", "cups", "books"];
    for index in 0..1000 {
        shop.offer(Product {
            code: format!("p-{index}"),
            category: categories[index % 4].to_owned(),
            price: index as i64 * 7 % 900 + 100,
            stock: Cell::new(200),
        });
    }
    shop.discounts.push(Box::new(Percentage(5)));
    shop.discounts.push(Box::new(ThirdFree("cups".to_owned())));
    shop.discounts.push(Box::new(Coupon { amount: 1500, least: 20000 }));
    let mut paid = Vec::new();
    let mut seed = 7i64;
    for id in 1..=200000 {
        let mut codes = Vec::new();
        for _ in 0..=id % 4 {
            seed = seed * 16807 % 2147483647;
            codes.push(format!("p-{}", seed % 1010));
        }
        let order = shop.order(id, format!("customer {}", seed % 5000), &codes);
        paid.push(shop.pay(&order));
    }
    println!(
        "{} {} {} {}",
        paid.iter().sum::<i64>(),
        paid.iter().max().unwrap_or(&0),
        shop.refused,
        shop.spent.len()
    );
    let mut spent: Vec<_> = shop.spent.iter().collect();
    spent.sort_by(|one, other| other.1.cmp(one.1));
    for (customer, spent) in spent.iter().take(10) {
        println!("{customer}: {spent}");
    }
    for category in categories {
        println!("{category}: {}", shop.sold.get(category).unwrap_or(&0));
    }
}
