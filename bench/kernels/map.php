<?php
$t0=hrtime(true);
$n=1000000; $ks=2000;
$m=[];
for($i=0;$i<$n;$i++){ $k=$i%$ks; $m[$k]=($m[$k]??0)+1; }
$s=0; for($k=0;$k<$ks;$k++){ $s+=$m[$k]??0; }
printf("%d %.2f\n",$s,($hrtime=hrtime(true)-$t0)/1e6);
