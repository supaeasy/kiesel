"""Läuft auf dem iPad als root: misst Laden und Rollen von Webseiten mit einer Testfassung, das laufende Kiesel ruht solange.
Vorher irgendein Hochformat-Bild als /root/kt/c.jpg ablegen. Aufruf: browser_ipad.py PROGRAMM NAME ADRESSE...
Eigene Testseiten: http://127.0.0.1:8100/cover (runde Bilder), /js (Rechnen), /voll (wenig Speicher frei). Bilder landen in /tmp."""
# Helfer auf dem iPad: Finger simulieren (Sicht des Betrachters im Hochformat) und Display auslesen
import fcntl,struct,os,time,sys,zlib,ctypes,mmap
def absr(f,c):
    b=bytearray(24); fcntl.ioctl(f,0x80184540+c,b); return struct.unpack('6i',b)[1:3]
def tap(x,y,w=768,h=1024):
    f=os.open('/dev/input/event0',os.O_RDWR); (x0,x1),(y0,y1)=absr(f,0x35),absr(f,0x36)
    ev=lambda t,c,v: struct.pack('=IIHHi',0,0,t,c,v); X=x0+(x1-x0)*x//w; Y=y0+(y1-y0)*y//h
    os.write(f,ev(3,0x2f,0)+ev(3,0x39,77)+ev(3,0x35,X)+ev(3,0x36,Y)+ev(1,330,1)+ev(3,0,X)+ev(3,1,Y)+ev(0,0,0)); time.sleep(.08)
    os.write(f,ev(3,0x2f,0)+ev(3,0x39,-1)+ev(1,330,0)+ev(0,0,0)); os.close(f)
def shot(p):
    c=os.open('/dev/dri/card0',os.O_RDWR); ids=(ctypes.c_uint32*8)(); r=bytearray(64); struct.pack_into('Q',r,8,ctypes.addressof(ids)); struct.pack_into('I',r,36,8); fcntl.ioctl(c,0xC04064A0,r)
    q=bytearray(104); struct.pack_into('I',q,12,ids[0]); fcntl.ioctl(c,0xC06864A1,q); fb=struct.unpack_from('I',q,16)[0]
    b=bytearray(struct.pack('7I',fb,0,0,0,0,0,0)); fcntl.ioctl(c,0xC01C64AD,b); _,w,h,pi,_,_,hd=struct.unpack('7I',b)
    d=bytearray(struct.pack('IIQ',hd,0,0)); fcntl.ioctl(c,0xC01064B3,d); m=mmap.mmap(c,pi*h,offset=struct.unpack_from('Q',d,8)[0]); a=m[:]; m.close(); os.close(c)
    rows=[]
    for y in range(h):
        l=a[y*pi:y*pi+w*4]; o=bytearray(w*3); o[0::3]=l[2::4]; o[1::3]=l[1::4]; o[2::3]=l[0::4]; rows.append(b'\0'+bytes(o))
    ch=lambda t,z: struct.pack('>I',len(z))+t+z+struct.pack('>I',zlib.crc32(t+z)); open(p,'wb').write(b'\x89PNG\r\n\x1a\n'+ch(b'IHDR',struct.pack('>IIBBBBB',w,h,8,2,0,0,0))+ch(b'IDAT',zlib.compress(b''.join(rows),1))+ch(b'IEND',b''))

def mitte():
    c=os.open('/dev/dri/card0',os.O_RDWR); ids=(ctypes.c_uint32*8)(); r=bytearray(64); struct.pack_into('Q',r,8,ctypes.addressof(ids)); struct.pack_into('I',r,36,8); fcntl.ioctl(c,0xC04064A0,r)
    q=bytearray(104); struct.pack_into('I',q,12,ids[0]); fcntl.ioctl(c,0xC06864A1,q); fb=struct.unpack_from('I',q,16)[0]
    b=bytearray(struct.pack('7I',fb,0,0,0,0,0,0)); fcntl.ioctl(c,0xC01C64AD,b); _,w,h,pi,_,_,hd=struct.unpack('7I',b)
    d=bytearray(struct.pack('IIQ',hd,0,0)); fcntl.ioctl(c,0xC01064B3,d); m=mmap.mmap(c,pi*h,offset=struct.unpack_from('Q',d,8)[0]); a=m[:]; m.close(); os.close(c)
    return not any(any(a[y*pi+(w//2-20)*4+k:y*pi+(w//2+20)*4+k:4]) for y in range(h//2-20,h//2+20) for k in(0,1,2))
# Messgerät: Finger bewegen und dabei Bildwechsel zählen
import threading,subprocess,signal,json,sys
T='/sys/kernel/tracing/'
def tw(f,v): open(T+f,'w').write(v)
tw('trace_clock','mono'); tw('buffer_size_kb','512'); tw('events/drm/drm_vblank_event_delivered/enable','1'); tw('tracing_on','1')
import re
class Bilder(threading.Thread):
    # jede Meldung des Kernels = ein neues Bild steht auf dem Display
    def __init__(s): super().__init__(daemon=True); s.t=[]; s.start()
    def run(s):
        f=os.open(T+'trace_pipe',os.O_RDONLY); r=b''
        while True:
            r+=os.read(f,65536); z=r.split(b'\n'); r=z.pop()
            for l in z:
                m=re.search(rb'\s(\d+\.\d+): drm_vblank_event_delivered',l)
                if m: s.t.append(float(m[1]))
B=Bilder(); jetzt=time.monotonic
ev=lambda t,c,v: struct.pack('=IIHHi',0,0,t,c,v)
def cpu(): return sum(map(int,open('/proc/stat').readline().split()[1:4]))
def finger(punkte,schritt=.0085,halten=0):
    # punkte: Liste (x,y) im Hochformat
    f=os.open('/dev/input/event0',os.O_RDWR); (x0,x1),(y0,y1)=absr(f,0x35),absr(f,0x36); W=lambda x:x0+int((x1-x0)*x/768); H_=lambda y:y0+int((y1-y0)*y/1024)
    t0=jetzt(); x,y=punkte[0]
    os.write(f,ev(3,0x2f,0)+ev(3,0x39,int(t0*10)%60000)+ev(3,0x35,W(x))+ev(3,0x36,H_(y))+ev(1,330,1)+ev(3,0,W(x))+ev(3,1,H_(y))+ev(0,0,0))
    for i,(x,y) in enumerate(punkte[1:],1):
        d=t0+i*schritt-jetzt()
        if d>0: time.sleep(d)
        os.write(f,ev(3,0x2f,0)+ev(3,0x35,W(x))+ev(3,0x36,H_(y))+ev(3,0,W(x))+ev(3,1,H_(y))+ev(0,0,0))
    if halten: time.sleep(halten)
    os.write(f,ev(3,0x2f,0)+ev(3,0x39,-1)+ev(1,330,0)+ev(0,0,0)); os.close(f); return t0
def linie(a,b,n): return [(a[0]+(b[0]-a[0])*i/n,a[1]+(b[1]-a[1])*i/n) for i in range(n+1)]
def miss(name,tun,nach=.8):
    time.sleep(.05); L=lesen(); c=cpu(); t=time.time(); t0=tun(); time.sleep(nach); d=time.time()-t; c=(cpu()-c)/d/2; time.sleep(.05)
    w=[x for x in B.t if x>=t0]
    if not w: print('%-26s keine Reaktion'%name,flush=True); return
    # Bildrate, solange sich etwas bewegt
    luecken=sorted(b-a for a,b in zip(w,w[1:])); mitte=luecken[len(luecken)//2]*1000 if luecken else 0; schlecht=luecken[int(len(luecken)*.95)]*1000 if luecken else 0
    print('%-26s erste Reaktion %3d ms, %3d Bilder, %.0f/s, typisch %.0f ms, schlechte %.0f ms, CPU %d %%, Platte %.1f MB'%(name,(w[0]-t0)*1000,len(w),len(w)/max(.05,w[-1]-w[0]),mitte,schlecht,c,lesen()[0]-L[0]),flush=True)
def ruhig(max=15,still=.7):
    # wartet, bis sich nichts mehr ändert; liefert Zeitpunkt des letzten Bildes
    t0=jetzt(); time.sleep(.1)
    while jetzt()-t0<max and jetzt()-(B.t[-1] if B.t and B.t[-1]>t0 else t0)<still: time.sleep(.05)
    return B.t[-1] if B.t and B.t[-1]>t0 else t0
def bereit(k,max=40):
    # Start fertig: das neue Fenster hat gezeichnet und ist zur Ruhe gekommen
    while jetzt()-k.t<max and sum(x>k.t+1 for x in B.t)<2: time.sleep(.05)
    l=ruhig(10,1.2); a=[x for x in B.t if x>k.t+1]; print('Start: erstes Bild %.1f s, fertig %.1f s'%((a[0] if a else 0)-k.t,l-k.t),flush=True)
class Kiesel:
    # eigene Testfassung neben der angehaltenen echten
    def __init__(s,env={},exe='/usr/local/bin/kiesel',tabs='https://www.tagesschau.de/\n',vor=[]):
        s.alt=[]
        while not s.alt: s.alt=[int(p) for p in subprocess.run(['pidof','kiesel'],capture_output=True,text=True).stdout.split()]; time.sleep(.3)
        E1=dict(x.split('=',1) for x in open(f'/proc/{s.alt[0]}/environ').read().split('\0') if '=' in x)
        D='/root/kt/.local/share'; os.makedirs(D+'/kiesel',exist_ok=True); open(D+'/kiesel/tabs','w').write(tabs); open(D+'/kiesel/plex','w').write('t')
        E1.update(HOME='/root/kt',XDG_DATA_HOME=D,KIESEL_PLEX_TV='http://127.0.0.1:8099',**env)
        # die echte Fassung beenden und ihren Neustarter anhalten, damit der Speicher stimmt
        s.eltern=int(open(f'/proc/{s.alt[0]}/stat').read().rsplit(')',1)[1].split()[1]); os.kill(s.eltern,signal.SIGSTOP)
        for p in s.alt: os.kill(p,signal.SIGTERM)
        time.sleep(1.5)
        s.log=open('/root/kt/log','w'); s.t=jetzt(); s.p=subprocess.Popen(vor+[exe],env=E1,stdout=s.log,stderr=s.log)
    def ende(s):
        s.p.terminate()
        try: s.p.wait(5)
        except Exception: s.p.kill()
        if not globals().get('BLEIBT'): fertig(s)
def fertig(s):
    os.kill(s.eltern,signal.SIGCONT); time.sleep(3)
def lesen():
    # von der Platte geholte MB und Seitenfehler mit Plattenzugriff
    v=dict(l.split() for l in open('/proc/vmstat')); r=0
    for l in open('/proc/self/mountstats'):
        if l.strip().startswith('bytes:'): r=int(l.split()[5]); break
    return r/1e6,int(v['pgmajfault'])
import http.server,shutil
EXE,NAME,SEITEN=sys.argv[1],sys.argv[2],sys.argv[3:]
JPG=open('/root/kt/c.jpg','rb').read()
KARTE='<div class="k %s"><img src="/c%d.jpg" loading=lazy decoding=async></div>'
COVER='''<!doctype html><title>cover</title><meta name=viewport content="width=device-width"><style>body{background:#222;margin:10px;display:grid;grid-template-columns:repeat(4,1fr);gap:14px}
.k{position:relative;aspect-ratio:2/3;overflow:hidden;background:#444}.r{border-radius:8px}.k img{width:100%;height:100%;object-fit:cover}.z img{transform:translateZ(0);backface-visibility:hidden}</style>'''+''.join(KARTE%(c,i) for i,c in enumerate(['r z']*4+['z']*4+['r']*4))
JS='''<!doctype html><title>js</title><p id=p>x<script>setTimeout(()=>{const t0=performance.now();let o=[];for(let r=0;r<12;r++){const a=[];for(let i=0;i<2e4;i++)a.push({i,s:'x'+(i*7919%10007)});a.sort((x,y)=>x.s<y.s?-1:1);
o.push(JSON.parse(JSON.stringify(a)).reduce((s,x)=>s+x.i%7,0));const d=document.createElement('div');for(let i=0;i<400;i++){const e=document.createElement('p');e.textContent=a[i].s;e.className='c'+i;d.append(e)}document.body.append(d);d.offsetHeight;d.remove()}
document.title='JS '+Math.round(performance.now()-t0)+' ms'},1500)</script>'''
VOLL=JS.replace('const t0','const H=window.H=[];for(let i=0;i<34;i++){const f=new Float64Array(5e5);for(let j=0;j<5e5;j++)f[j]=j%997;H.push(f)}const t0').replace('r<12','r<8').replace('JS ','VOLL ')
# Wie die Hermes-Bibliothek: 300 Cover auf eigenen Ebenen, rollt von selbst nach unten
VIELE=COVER.split('</style>')[0].replace('.k{','.k{')+'</style>'+''.join(KARTE%('r z',i) for i in range(300))+'''<script>let y=0;const t=setInterval(()=>{scrollTo(0,y+=250);if(y>document.body.scrollHeight)clearInterval(t)},200)</script>'''
class S(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def do_GET(s):
        b,t=(JPG,'image/jpeg') if s.path.endswith('.jpg') else (VOLL.replace('i<34','i<150').encode(),'text/html') if 'uferlos' in s.path else (VIELE.encode(),'text/html') if 'viele' in s.path else (COVER.encode(),'text/html') if 'cover' in s.path else (VOLL.encode(),'text/html') if 'voll' in s.path else (JS.encode(),'text/html') if 'js' in s.path else (b'','text/plain')
        s.send_response(200); s.send_header('Content-Type',t); s.send_header('Content-Length',str(len(b))); s.end_headers(); s.wfile.write(b)
threading.Thread(target=http.server.ThreadingHTTPServer(('127.0.0.1',8100),S).serve_forever,daemon=True).start()
def web():
    r=[0,0]
    for p in subprocess.run(['pidof','WebKitWebProcess'],capture_output=True,text=True).stdout.split():
        try: a=open(f'/proc/{p}/stat').read().rsplit(')',1)[1].split(); r[0]+=int(a[11]); r[1]+=int(a[12])
        except Exception: pass
    return r
def vm(): v=dict(l.split() for l in open('/proc/vmstat')); return int(v['pgpgin'])/1024,int(v['pgmajfault'])
def tippe(url):
    k0=None
os.makedirs('/root/kt/.local/share/kiesel',exist_ok=True); shutil.rmtree('/root/kt/.local/share/kiesel/web',ignore_errors=True)
open('/sys/block/zram0/uevent').close()
erste=True
for url in SEITEN:
    k=Kiesel(dict(a.split('=',1) for a in os.environ.get('EXTRA','').split()),exe=EXE,tabs=url+'\tT\n')
    try:
        bereit(k); time.sleep(8); w0,v0,t0=web(),vm(),jetzt(); finger([(256,610)]*2,.06)
        letzt,still,ende=w0,0,None
        while jetzt()-t0<(58 if 'viele' in url else 32):
            time.sleep(.5); w=web(); d=sum(w)-sum(letzt); letzt=w; still=still+1 if d<8 else 0
            if still>=4 and jetzt()-t0>5: ende=jetzt()-t0-2; break
        b=[x for x in B.t if x>t0+.6]
        w=web(); v=vm()
        print('%s | %s | ruhig nach %s | Seite rechnet %.1f s, Kernel %.1f s | gelesen %.0f MB, Seitenfehler %d'%(NAME,url[:40],'%.1f s'%ende if ende else '>32 s',(w[0]-w0[0])/100,(w[1]-w0[1])/100,v[0]-v0[0],v[1]-v0[1]),flush=True)
        M=dict((l.split(':')[0],int(l.split()[1])//1024) for l in open('/proc/meminfo')); g=0
        for p in subprocess.run(['pidof','WebKitWebProcess'],capture_output=True,text=True).stdout.split():
            g+=sum(int(l.split()[1]) for l in open(f'/proc/{p}/status') if l.startswith(('VmRSS','VmSwap')))//1024
        print('    Seite belegt %d MB, Grafik und geteilt %d MB, ausgelagert %d MB, frei %d MB'%(g,M['Shmem'],M['SwapTotal']-M['SwapFree'],M['MemAvailable']),flush=True)
        if 'viele' in url: shot('/tmp/viele_%s.png'%NAME)
        elif 'cover' in url: shot('/tmp/cover_%s.png'%NAME)
        elif 'js' in url or 'voll' in url: print('   ',open('/root/kt/.local/share/kiesel/tabs').read().strip().split('\t')[-1],flush=True)
        else:
            miss('   rollen',lambda:finger(linie((384,850),(384,350),30)),1.2); miss('   nochmal',lambda:finger(linie((384,850),(384,350),30)),1.2); shot('/tmp/seite_%s.png'%NAME)
    finally: k.ende()
    print('   ', sum('Memory pressure' in l for l in open('/root/kt/log')),'x aufgeräumt;',sorted({l.strip()[14:90] for l in open('/root/kt/log') if 'MESA: warning' in l}),flush=True)
