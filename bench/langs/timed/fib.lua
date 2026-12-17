local function fib(n)
  if n < 2 then return n end
  return fib(n - 1) + fib(n - 2)
end

local t0 = os.clock()
local r = fib(32)
print(r, string.format("%.3f", (os.clock() - t0) * 1000))
