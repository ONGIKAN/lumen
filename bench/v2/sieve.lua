local t0 = os.clock()
local n = 2000000
local mark = {}
for i = 0, n - 1 do mark[i] = 0 end
local cnt = 0
for i = 2, n - 1 do
  if mark[i] == 0 then
    cnt = cnt + 1
    for j = i * i, n - 1, i do mark[j] = 1 end
  end
end
print(cnt, string.format("%.3f", (os.clock() - t0) * 1000))
