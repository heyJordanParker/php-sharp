fn main() {
    for i in 0..200000 {
        println!("line {i} of {}", i * 7 % 1000);
    }
}
