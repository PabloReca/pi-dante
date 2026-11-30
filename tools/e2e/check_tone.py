import array,math,sys
a=array.array('i'); a.frombytes(open('/tmp/pdt/rx.raw','rb').read())
ok=True
for name,L in (('L',a[0::2]),('R',a[1::2])):
    n=len(L); first=next((i for i,v in enumerate(L) if abs(v)>1e6),None)
    if first is None: print(name,'NO TONE, peak',max(map(abs,L))); ok=False; continue
    s=L[first+24000:n-4800]; pk=max(map(abs,s)); w=2*math.pi*997/48000; k=2*math.cos(w)
    bad=[i for i in range(1,len(s)-1) if abs(s[i+1]+s[i-1]-k*s[i])>pk*1e-4+1024]
    print(name,'frames',n,'tone starts',first,'peak',round(pk/2**31,5),'checked',len(s),'glitches',len(bad),bad[:8])
    ok&=abs(pk/2**31-0.1)<0.001 and not bad
print('RESULT','OK' if ok else 'FAIL')
sys.exit(0 if ok else 1)
