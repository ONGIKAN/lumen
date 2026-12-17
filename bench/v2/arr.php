<?php
$n=2000000; $a=array_fill(0,$n,0);
$t0=hrtime(true);
for($i=0;$i<$n;$i++){ $a[$i]=$i%97; }
$s=0; for($i=0;$i<$n;$i++){ $s+=$a[$i]; }
printf("%d %.3f\n",$s,(hrtime(true)-$t0)/1e6);
