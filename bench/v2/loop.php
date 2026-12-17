<?php
$m=(int)getenv("LMBENCH_M"); if($m<=0) $m=1000;
$t0=hrtime(true);
$s=0;
for($i=1;$i<=20000000;$i++){ $s+=($i*37)%$m; }
printf("%d %.3f\n",$s,(hrtime(true)-$t0)/1e6);
