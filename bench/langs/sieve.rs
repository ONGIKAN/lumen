fn main() {
    let n = 2_000_000usize;
    let mut mark = vec![false; n];
    let mut cnt: i64 = 0;
    for i in 2..n {
        if !mark[i] {
            cnt += 1;
            let mut j = i * i;
            while j < n {
                mark[j] = true;
                j += i;
            }
        }
    }
    println!("{}", cnt);
}
