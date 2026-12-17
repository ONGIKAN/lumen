<?php
function fib($n){ return $n<2?$n:fib($n-1)+fib($n-2); }
$t0=hrtime(true);
$r=fib(32);
printf("%d %.3f\n",$r,(hrtime(true)-$t0)/1e6);
