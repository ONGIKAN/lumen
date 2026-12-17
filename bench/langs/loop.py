s = 0
for i in range(1, 20000001):
    s += (i * 37) % 1000
print(s)
