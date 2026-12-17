fn main() {
    let mut s: i64 = 0;
    for i in 1..=20_000_000i64 {
        s += (i * 37) % 1000;
    }
    println!("{}", s);
}
