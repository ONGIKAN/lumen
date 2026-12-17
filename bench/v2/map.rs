use std::collections::HashMap;
use std::time::Instant;
fn main(){
    let (n, ks) = (1_000_000usize, 2000usize);
    let t0 = Instant::now();
    let mut m: HashMap<i64,i64> = HashMap::new();
    for i in 0..n { let k=(i%ks) as i64; *m.entry(k).or_insert(0) += 1; }
    let mut s=0i64; for k in 0..ks as i64 { s += *m.get(&k).unwrap_or(&0); }
    println!("{} {:.2}", s, t0.elapsed().as_secs_f64()*1000.0);
}
