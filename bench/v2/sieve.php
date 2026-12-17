<?php
$n=2000000; $mark=array_fill(0,$n,0); $cnt=0;
$t0=hrtime(true);
for($i=2;$i<$n;$i++){ if(!$mark[$i]){ $cnt++; for($j=$i*$i;$j<$n;$j+=$i) $mark[$j]=1; } }
printf("%d %.3f\n",$cnt,(hrtime(true)-$t0)/1e6);
