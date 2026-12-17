use std::time::Instant;
fn main(){
    let n=10_000_000usize;
    let t0=Instant::now();
    let mut s=0.0f64;
    for i in 0..n { s += 1.0/((i+1) as f64); }
    println!("{} {:.2}", (s*1e9) as i64, t0.elapsed().as_secs_f64()*1000.0);
}
