fn main() {
    let mut ends: Vec<i64> = Vec::new();
    let mut x = 11i64;
    for i in 0..300000i64 {
        x = x * 48271 % 2147483647;
        let value = x % 1000000 + i;
        let mut low = 0;
        let mut high = ends.len();
        while low < high {
            let middle = (low + high) / 2;
            if ends[middle] < value {
                low = middle + 1;
            } else {
                high = middle;
            }
        }
        if low == ends.len() {
            ends.push(value);
        } else {
            ends[low] = value;
        }
    }
    println!("{} {}", ends.len(), ends[ends.len() / 2]);
}
