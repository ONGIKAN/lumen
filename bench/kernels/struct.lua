local n=1000000
local t0=os.clock()
local ps={}
for i=1,n do ps[i]={x=i-1,y=(i-1)*2} end
local s=0
for i=1,n do s=s+ps[i].x+ps[i].y end
print(s, string.format("%.2f",(os.clock()-t0)*1000))
