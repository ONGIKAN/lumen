use std::time::Instant;
fn qs(a:&mut [i64], lo:isize, hi:isize){
    let (mut lo, mut hi)=(lo,hi);
    while lo<hi {
        let p=a[((lo+hi)/2) as usize]; let (mut i,mut j)=(lo,hi);
        while i<=j { while a[i as usize]<p {i+=1;} while a[j as usize]>p {j-=1;}
            if i<=j { a.swap(i as usize,j as usize); i+=1; j-=1; } }
        if j-lo<hi-i { if lo<j {qs(a,lo,j);} lo=i; } else { if i<hi {qs(a,i,hi);} hi=j; }
    }
}
fn main(){
    let n=100000usize; let mut x:i64=12345;
    let mut a=vec![0i64;n];
    for i in 0..n { x=(x*1103515245+12345)&0x7fffffff; a[i]=x%100000; }
    let t0=Instant::now();
    qs(&mut a,0,(n-1) as isize);
    let mut s=0i64; let mut i=0; while i<n { s+=a[i]; i+=997; }
    println!("{} {:.2}", s, t0.elapsed().as_secs_f64()*1000.0);
}
