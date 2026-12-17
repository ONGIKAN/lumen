local t0 = os.clock()
local m = tonumber(os.getenv("LMBENCH_M") or "1000")
local s = 0
for i = 1, 20000000 do
  s = s + (i * 37) % m
end
print(s, string.format("%.3f", (os.clock() - t0) * 1000))
