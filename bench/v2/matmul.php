<?php
$n=192; $nn=$n*$n;
$a=[]; $b=[]; $c=array_fill(0,$nn,0.0);
for($i=0;$i<$nn;$i++){ $a[$i]=(float)(($i*37)%1000); $b[$i]=(float)(($i*91)%1000); }
$t0=hrtime(true);
for($r=0;$r<$n;$r++){ for($col=0;$col<$n;$col++){
  $acc=0.0;
  for($k=0;$k<$n;$k++){ $acc+=$a[$r*$n+$k]*$b[$k*$n+$col]; }
  $c[$r*$n+$col]=$acc; } }
$tot=0.0; foreach($c as $v){ $tot+=$v; }
printf("%d %.2f\n",(int)$tot,(hrtime(true)-$t0)/1e6);
