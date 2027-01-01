fn main() {
    let (mut prices, mut counts) = (Vec::new(), Vec::new());
    let mut x = 29i64;
    for _ in 0..5000 {
        x = x * 48271 % 2147483647;
        prices.push(x % 500 + 1);
        counts.push(x / 500 % 9);
    }
    let mut sum = 0;
    for turn in 0..60 {
        let sold: Vec<i64> =
            prices.iter().zip(&counts).filter(|(_, count)| **count > turn % 4).map(|(price, count)| price * count).collect();
        let weeks: Vec<i64> = sold.chunks(7).map(|week| week.iter().sum()).collect();
        let rises = weeks.windows(2).filter(|pair| pair[1] > pair[0]).count() as i64;
        let (high, low): (Vec<i64>, Vec<i64>) = weeks.iter().partition(|week| **week > 9000);
        sum = (sum * 31 + rises * 7 + high.len() as i64 * 3 + low.len() as i64) % 1000003;
    }
    println!("{sum}");
}
