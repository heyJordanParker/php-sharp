fn spelled(number: usize, ones: &[&str], tens: &[&str]) -> String {
    if number < 20 {
        return ones[number].to_string();
    }
    if number < 100 {
        let rest = number % 10;
        return if rest == 0 { tens[number / 10].to_string() } else { format!("{}-{}", tens[number / 10], ones[rest]) };
    }
    let size = if number < 1000 { 100 } else { 1000 };
    let first = format!("{} {}", spelled(number / size, ones, tens), if size == 100 { "hundred" } else { "thousand" });
    if number % size == 0 { first } else { format!("{first} {}", spelled(number % size, ones, tens)) }
}

fn main() {
    let ones: Vec<&str> = "zero one two three four five six seven eight nine ten eleven twelve thirteen fourteen fifteen sixteen seventeen eighteen nineteen".split(' ').collect();
    let tens: Vec<&str> = "none ten twenty thirty forty fifty sixty seventy eighty ninety".split(' ').collect();
    let mut length = 0;
    let mut last = String::new();
    for number in 0..12000 {
        last = spelled(number * 7 % 99991, &ones, &tens);
        length += last.chars().count();
    }
    println!("{length} {last}");
}
