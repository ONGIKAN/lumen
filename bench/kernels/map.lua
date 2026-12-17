local n,ks=1000000,2000
local t0=os.clock()
local m={}
for i=0,n-1 do local k=i%ks; m[k]=(m[k] or 0)+1 end
local s=0
for k=0,ks-1 do s=s+(m[k] or 0) end
print(s, string.format("%.2f",(os.clock()-t0)*1000))
