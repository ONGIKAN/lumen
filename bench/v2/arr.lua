local t0 = os.clock()
local n = 2000000
local a = {}
for i = 0, n - 1 do a[i] = i % 97 end
local s = 0
for i = 0, n - 1 do s = s + a[i] end
print(s, string.format("%.3f", (os.clock() - t0) * 1000))
