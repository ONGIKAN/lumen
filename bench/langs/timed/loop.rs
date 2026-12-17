use std::time::Instant;
fn main(){let t0=Instant::now();
let m: i64 = std::env::var("LMBENCH_M").ok().and_then(|v| v.parse().ok()).unwrap_or(1000);
let mut s: i64 = 0;
for i in 1..=20_000_000i64 { s += (i * 37) % m; }
println!("{} {:.3}", s, t0.elapsed().as_secs_f64()*1000.0);}
