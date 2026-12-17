use std::time::Instant;
fn main(){
    let n=192usize; let nn=n*n;
    let mut a=vec![0.0f64;nn]; let mut b=vec![0.0f64;nn]; let mut c=vec![0.0f64;nn];
    for i in 0..nn { a[i]=((i*37)%1000) as f64; b[i]=((i*91)%1000) as f64; }
    let t0=Instant::now();
    for r in 0..n { for col in 0..n {
        let mut acc=0.0; for k in 0..n { acc+=a[r*n+k]*b[k*n+col]; } c[r*n+col]=acc; } }
    let tot:f64=c.iter().sum();
    println!("{} {:.2}", tot as i64, t0.elapsed().as_secs_f64()*1000.0);
}
