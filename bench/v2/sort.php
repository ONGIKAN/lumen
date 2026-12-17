<?php
function qs(&$a,$lo,$hi){
  while($lo<$hi){
    $p=$a[($lo+$hi)>>1]; $i=$lo; $j=$hi;
    while($i<=$j){ while($a[$i]<$p)$i++; while($a[$j]>$p)$j--;
      if($i<=$j){ $t=$a[$i];$a[$i]=$a[$j];$a[$j]=$t;$i++;$j--; } }
    if($j-$lo<$hi-$i){ if($lo<$j)qs($a,$lo,$j); $lo=$i; } else { if($i<$hi)qs($a,$i,$hi); $hi=$j; }
  }
}
$n=100000; $x=12345; $a=array_fill(0,$n,0);
for($i=0;$i<$n;$i++){ $x=($x*1103515245+12345)&0x7fffffff; $a[$i]=$x%100000; }
$t0=hrtime(true);
qs($a,0,$n-1);
$s=0; for($i=0;$i<$n;$i+=997){ $s+=$a[$i]; }
printf("%d %.2f\n",$s,(hrtime(true)-$t0)/1e6);
