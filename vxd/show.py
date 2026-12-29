import pickle,sys
out,refs,calls,st=pickle.load(open('dis.pkl','rb'))
for f in sys.argv[1:]:
    f,_,mx=f.partition(':'); f=int(f,16); L=[x for x in out if x[0]==f]; print('\n### %08x (%d Befehle) gerufen von %s'%(f,len(L),' '.join('%08x'%c for c in calls.get(f,[])[:6])))
    for x in L[:int(mx or 400)]: print('%05x %-7s %s %s'%(x[1]&0xfffff,x[2],x[3],x[4]))
