fn main() {
    let coins = [1usize, 2, 5, 10, 20, 50, 100, 200];
    let most = 100000usize;
    let mut ways = vec![0i64; most + 1];
    ways[0] = 1;
    for coin in coins {
        for sum in coin..=most {
            ways[sum] = (ways[sum] + ways[sum - coin]) % 1000000007;
        }
    }
    let mut fewest = vec![1000000i64; most + 1];
    fewest[0] = 0;
    for sum in 1..=most {
        for coin in [1usize, 7, 31, 113] {
            if coin <= sum && fewest[sum - coin] + 1 < fewest[sum] {
                fewest[sum] = fewest[sum - coin] + 1;
            }
        }
    }
    println!("{} {} {}", ways[most], fewest[most], fewest[most - 1]);
}
