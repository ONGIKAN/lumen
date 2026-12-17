<?php
$n=10000000;
$t0=hrtime(true);
$s=0.0;
for($i=0;$i<$n;$i++){ $s+=1.0/($i+1); }
printf("%d %.2f\n",(int)($s*1e9),(hrtime(true)-$t0)/1e6);
