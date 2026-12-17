#!/bin/bash
set -u
cd "$(dirname "$0")"
export PATH="$HOME/.cargo/bin:/opt/go/bin:$PATH"
L=/home/user/Doubao/chats/38459291799475202/lumen/target/debug/lumen
for k in fib loop sieve arr float map sort struct matmul; do
  cc -O2 -w $k.c -o $k.c.bin || echo "FAIL c $k"
  g++ -O2 -w $k.cpp -o $k.cpp.bin || echo "FAIL cpp $k"
  rustc -O -o $k.rs.bin $k.rs 2>/dev/null || echo "FAIL rs $k"
  go build -o $k.go.bin $k.go || echo "FAIL go $k"
  $L build $k.lm -o $k.lm.bin >/dev/null || echo "FAIL lm $k"
done
/home/user/tmpgodot/jdk17/bin/javac *.java 2>/dev/null || echo "FAIL java"
echo build-done
