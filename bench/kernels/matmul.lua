local n=192; local nn=n*n
local a,b,c={},{},{}
for i=1,nn do a[i]=((i-1)*37)%1000; b[i]=((i-1)*91)%1000; c[i]=0.0 end
local t0=os.clock()
for r=0,n-1 do for col=0,n-1 do
  local acc=0.0
  for k=0,n-1 do acc=acc+a[r*n+k+1]*b[k*n+col+1] end
  c[r*n+col+1]=acc
end end
local tot=0.0
for i=1,nn do tot=tot+c[i] end
print(math.floor(tot), string.format("%.2f",(os.clock()-t0)*1000))
