import sys,struct,re,collections,pickle
from capstone import *
b=open(sys.argv[1],'rb').read(); B=0x80612000; T0,T1=0x80612eb0,0x80612eb0+86604
md=Cs(CS_ARCH_ARM,CS_MODE_THUMB); md.skipdata=True
I=list(md.disasm(b[T0-B:T1-B],T0))
def cs(a):
    if B<=a<B+0x24000:
        s=b[a-B:a-B+90].split(b'\0')[0]
        if len(s)>3 and all(32<=c<127 for c in s): return s.decode()
out=[];reg={};refs=collections.defaultdict(list);fun=T0;starts=set();calls=collections.defaultdict(list)
for n,i in enumerate(I):
    o=i.op_str; note=''
    if i.mnemonic=='push' and 'lr' in o: fun=i.address; starts.add(fun); reg={}
    m=re.match(r'(\w+), #(-?0x[0-9a-f]+|-?\d+)$',o)
    if m and i.mnemonic in('movw','mov.w','movs','mov'): reg[m[1]]=int(m[2],0)&0xffffffff
    elif m and i.mnemonic=='movt': reg[m[1]]=reg.get(m[1],0)&0xffff|int(m[2],0)<<16
    elif i.mnemonic=='add' and re.match(r'\w+, pc$',o):
        r=o.split(',')[0]
        if r in reg:
            a=(reg[r]+i.address+4)&0xffffffff; reg[r]=a; note='= %08x %s'%(a,cs(a) or ''); refs[a].append((fun,i.address))
    if i.mnemonic=='movt' and m and B<=reg[m[1]]<B+0x24000: a=reg[m[1]]; note='= %08x %s'%(a,cs(a) or ''); refs[a].append((fun,i.address))
    if i.mnemonic in('bl','blx') and o.startswith('#'): calls[int(o[1:],16)].append(fun)
    out.append((fun,i.address,i.mnemonic,o,note))
pickle.dump((out,dict(refs),dict(calls),sorted(starts)),open(sys.argv[2],'wb'))
print('Funktionen',len(starts))
print('Verweise in __const (Firmware/Tabellen):')
for a in sorted(refs):
    if 0x80628830<=a<0x80632000: print('  %08x <-'%a,' '.join('%08x'%f for f,_ in refs[a][:5]))
print('Texte:'); 
for a in sorted(refs):
    if cs(a) and a<0x80628830: print('  ',cs(a)[:70],'<-',' '.join('%08x'%f for f,_ in refs[a][:3]))
size=collections.Counter(f for f,*_ in out); print('Grösste:',[('%08x'%f,n) for f,n in size.most_common(14)])
# Registerzugriffe je Funktion
W=collections.defaultdict(set)
for f,a,m,o,_ in out:
    x=re.search(r'#(0x6[0-9a-f]{2}|0x2(?:00|08)|0x8[04]|0xf[8c]|0x10[048c]|0x34[048c]|0x350)\]?$',o)
    if x and m.startswith(('str','ldr','add','mov')): W[f].add(x[1])
print('Kernregister:'); [print('  %08x'%f,sorted(v)) for f,v in W.items() if len(v)>2]
