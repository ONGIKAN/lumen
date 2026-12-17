fn main() {
    let n = 2_000_000usize;
    let mut a = vec![0i64; n];
    for i in 0..n {
        a[i] = (i % 97) as i64;
    }
    let mut s: i64 = 0;
    for i in 0..n {
        s += a[i];
    }
    println!("{}", s);
}
