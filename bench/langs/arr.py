n = 2000000
a = [0] * n
for i in range(n):
    a[i] = i % 97
s = 0
for i in range(n):
    s += a[i]
print(s)
