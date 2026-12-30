use std::cell::Cell;
use std::cell::RefCell;
use std::cmp::Reverse;
use std::collections::BinaryHeap;
use std::collections::HashMap;
use std::rc::Rc;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    Buy,
    Sell,
}

struct Order {
    id: i64,
    side: Side,
    price: i64,
    left: Cell<i64>,
}

#[derive(Clone, Copy)]
struct Trade {
    #[expect(dead_code)]
    buyer: i64,
    #[expect(dead_code)]
    seller: i64,
    price: i64,
    quantity: i64,
}

struct Queued {
    rank: Reverse<(i64, i64)>,
    order: Rc<Order>,
}

impl PartialEq for Queued {
    fn eq(&self, other: &Self) -> bool {
        self.rank == other.rank
    }
}

impl Eq for Queued {}

impl PartialOrd for Queued {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Queued {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.rank.cmp(&other.rank)
    }
}

#[derive(Default)]
struct Market<'a> {
    buyers: BinaryHeap<Queued>,
    sellers: BinaryHeap<Queued>,
    listeners: Vec<Box<dyn Fn(Trade) + 'a>>,
    open: HashMap<i64, Rc<Order>>,
}

impl Market<'_> {
    fn place(&mut self, order: Order) {
        let order = Rc::new(order);
        self.open.insert(order.id, Rc::clone(&order));
        let (queue, price) = match order.side {
            Side::Buy => (&mut self.buyers, -order.price),
            Side::Sell => (&mut self.sellers, order.price),
        };
        queue.push(Queued { rank: Reverse((price, order.id)), order });
        self.fit();
    }

    fn fit(&mut self) {
        while let (Some(buyer), Some(seller)) = (self.buyers.peek(), self.sellers.peek()) {
            let (buyer, seller) = (Rc::clone(&buyer.order), Rc::clone(&seller.order));
            if buyer.price < seller.price {
                break;
            }
            let quantity = buyer.left.get().min(seller.left.get());
            let price = if buyer.id < seller.id { buyer.price } else { seller.price };
            let trade = Trade { buyer: buyer.id, seller: seller.id, price, quantity };
            for order in [&buyer, &seller] {
                order.left.set(order.left.get() - quantity);
                if order.left.get() == 0 {
                    self.open.remove(&order.id);
                }
            }
            if buyer.left.get() == 0 {
                self.buyers.pop();
            }
            if seller.left.get() == 0 {
                self.sellers.pop();
            }
            for listener in &self.listeners {
                listener(trade);
            }
        }
    }
}

fn main() {
    let turnover = Cell::new(0);
    let volumes = RefCell::new(HashMap::<i64, i64>::new());
    let mut market = Market::default();
    market.listeners.push(Box::new(|trade| turnover.set(turnover.get() + trade.price * trade.quantity)));
    market.listeners.push(Box::new(|trade| *volumes.borrow_mut().entry(trade.price).or_default() += trade.quantity));
    let mut seed = 3i64;
    for id in 1..=200000 {
        seed = seed * 16807 % 2147483647;
        let side = if seed % 2 == 0 { Side::Buy } else { Side::Sell };
        let price = 1000 + seed % 97 - if side == Side::Buy { 10 } else { 0 };
        market.place(Order { id, side, price, left: Cell::new(seed % 40 + 1) });
    }
    println!("{} {} {}", turnover.get(), market.open.len(), volumes.borrow().len());
    let volumes = volumes.borrow();
    let mut largest: Vec<_> = volumes.iter().collect();
    largest.sort_by(|one, other| other.1.cmp(one.1).then(one.0.cmp(other.0)));
    for (price, volume) in largest.iter().take(5) {
        println!("{price} {volume}");
    }
}
