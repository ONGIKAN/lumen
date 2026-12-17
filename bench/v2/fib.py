import time
def fib(n):
    return n if n < 2 else fib(n - 1) + fib(n - 2)

t0 = time.perf_counter()
r = fib(32)
print(r, round((time.perf_counter() - t0) * 1000, 3))
