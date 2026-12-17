use std::time::Instant;
struct P{x:i64,y:i64}
fn main(){
    let n=1_000_000usize;
    let t0=Instant::now();
    let mut ps:Vec<P>=Vec::with_capacity(n);
    for i in 0..n { ps.push(P{x:i as i64,y:i as i64*2}); }
    let mut s=0i64; for p in &ps { s+=p.x+p.y; }
    println!("{} {:.2}", s, t0.elapsed().as_secs_f64()*1000.0);
}
