"""Check recordings of the 997 Hz oscillator at -9 dBFS: present on both channels, without glitches.
Usage: check_tone.py [file ...] (default: both recordings of network_loop.sh)."""
import array,math,sys
ok=True
for path in sys.argv[1:] or ['/tmp/pdt/a.raw','/tmp/pdt/b.raw']:
  a=array.array('i'); a.frombytes(open(path,'rb').read())
  for name,L in (('L',a[0::2]),('R',a[1::2])):
    name=f'{path} {name}'
    n=len(L); first=next((i for i,v in enumerate(L) if abs(v)>1e6),None)
    if first is None: print(name,'NO TONE, peak',max(map(abs,L),default=0)); ok=False; continue
    s=L[first+24000:n-4800]; pk=max(map(abs,s)); w=2*math.pi*997/48000; k=2*math.cos(w)
    bad=[i for i in range(1,len(s)-1) if abs(s[i+1]+s[i-1]-k*s[i])>pk*1e-4+1024]
    print(name,'frames',n,'tone starts',first,'peak',round(pk/2**31,5),'checked',len(s),'glitches',len(bad),bad[:8])
    ok&=abs(pk/2**31-10**(-9/20))<0.001 and not bad
print('RESULT','OK' if ok else 'FAIL')
sys.exit(0 if ok else 1)
