local n=10000000
local t0=os.clock()
local s=0.0
for i=1,n do s=s+1.0/i end
print(math.floor(s*1e9), string.format("%.2f",(os.clock()-t0)*1000))
