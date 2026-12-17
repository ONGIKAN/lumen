use std::time::Instant;
fn fib(n:i64)->i64{if n<2{n}else{fib(n-1)+fib(n-2)}}
fn main(){let t0=Instant::now();
let out;{let r=fib(32);out=format!("{}",r);}
println!("{} {:.3}", out, t0.elapsed().as_secs_f64()*1000.0);}
