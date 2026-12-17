local a={}
local function qs(lo,hi)
  while lo<hi do
    local p=a[math.floor((lo+hi)/2)]; local i,j=lo,hi
    while i<=j do
      while a[i]<p do i=i+1 end
      while a[j]>p do j=j-1 end
      if i<=j then a[i],a[j]=a[j],a[i]; i=i+1; j=j-1 end
    end
    if j-lo<hi-i then if lo<j then qs(lo,j) end; lo=i else if i<hi then qs(i,hi) end; hi=j end
  end
end
local n=100000; local x=12345
for i=1,n do x=(x*1103515245+12345)%2147483648; a[i]=x%100000 end
local t0=os.clock()
qs(1,n)
local s=0
for i=1,n,997 do s=s+a[i] end
print(s, string.format("%.2f",(os.clock()-t0)*1000))
