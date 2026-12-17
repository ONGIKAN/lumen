local s = 0
for i = 1, 20000000 do
  s = s + (i * 37) % 1000
end
print(s)
