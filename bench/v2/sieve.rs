use std::time::Instant;
fn main(){let t0=Instant::now();
let out;{let n=2_000_000usize;let mut mark=vec![false;n];let mut cnt:i64=0;for i in 2..n{if !mark[i]{cnt+=1;let mut j=i*i;while j<n{mark[j]=true;j+=i;}}}out=format!("{}",cnt);}
println!("{} {:.3}", out, t0.elapsed().as_secs_f64()*1000.0);}
