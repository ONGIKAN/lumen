<?php
class P{ public $x; public $y; function __construct($x,$y){$this->x=$x;$this->y=$y;} }
$n=1000000;
$t0=hrtime(true);
$ps=[];
for($i=0;$i<$n;$i++){ $ps[]=new P($i,$i*2); }
$s=0; foreach($ps as $p){ $s+=$p->x+$p->y; }
printf("%d %.2f\n",$s,(hrtime(true)-$t0)/1e6);
