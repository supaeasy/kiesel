"""Läuft auf dem iPad als root: spielt Plex-Filme stumm ab 40 % und misst Last und ausgelassene Bilder.
Aufruf: film_ipad.py ADRESSE_DES_PLEX_SERVERS FILMNUMMER... (Adresse z. B. 192.168.1.10). Meldet Plex keine Position, nichts gilt als gesehen."""
import sys,json,re,urllib.request,urllib.parse,urllib.error,uuid
D='/root/.local/share/kiesel/'; acc=open(D+'plex').read().strip(); cl=open(D+'client').read().strip()
H={'Accept':'application/json','X-Plex-Product':'Kiesel','X-Plex-Version':'0.1','X-Plex-Client-Identifier':cl,'X-Plex-Platform':'Linux','X-Plex-Device':'iPad mini','X-Plex-Device-Name':'Kiesel'}
sec=[acc]
def clean(s):
    for t in sec: s=s.replace(t,'***')
    return s
def get(u,t,n=None,h={}):
    r=urllib.request.Request(u,headers={**H,'X-Plex-Token':t,**h})
    try:
        with urllib.request.urlopen(r,timeout=12) as x: return x.status,x.read(n) if n else x.read()
    except urllib.error.HTTPError as e: return e.code,e.read()
    except Exception as e: return 0,str(e).encode()
s,b=get('https://plex.tv/api/v2/resources?includeHttps=1',acc)
base=tok=None
for d in json.loads(b):
    if 'server' in d.get('provides','').split(','):
        sec.append(d.get('accessToken') or 'x'*40)
        for c in d['connections']:
            if c.get('local') and sys.argv[1].replace('.','-') in c['uri']: base,tok=c['uri'],d['accessToken']; print('Server',d.get('productVersion'),d.get('platform'),'eigener:',d.get('owned'))
KEYS=[int(k) for k in sys.argv[2:]]; WELCHE=range(len(KEYS)); PLAN=["mess","bild"]; AB=.4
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
# Zwischenstück auf dem iPad: wählt Testfilme als „Weiterschauen“ (Start bei 40 %), verschluckt Positionsmeldungen, leitet Filme direkt um
import http.server,time,threading,sys
wahl=[]
for k in KEYS:
    m=json.loads(get(f'{base}/library/metadata/{k}',tok)[1])['MediaContainer']['Metadata'][0]; me=m['Media'][0]
    m['viewOffset']=int(m['duration']*AB); wahl.append(m); print(len(wahl)-1,k,me['videoCodec'],me['width'],me['height'],me.get('videoFrameRate'),me.get('bitrate'),me.get('audioCodec'),me.get('audioChannels'),flush=True)
da=[]
class P(http.server.BaseHTTPRequestHandler):
    def log_message(s,*a): pass
    def raus(s,c,b,t='application/json',x={}):
        s.send_response(c); s.send_header('Content-Type',t); s.send_header('Content-Length',str(len(b)))
        for k,v in x.items(): s.send_header(k,v)
        s.end_headers(); s.wfile.write(b)
    def do_GET(s):
        p=s.path; da.append(p)
        if p.startswith('/api/v2/resources'): return s.raus(200,json.dumps([{'name':'T','provides':'server','accessToken':'t','connections':[{'uri':'http://127.0.0.1:8099','local':True}]}]).encode())
        if p.startswith('/:/timeline'):
            q=urllib.parse.parse_qs(urllib.parse.urlparse(p).query); print('  %.1f %s %s'%(time.time()%10000,q['state'][0],q['time'][0]),flush=True); return s.raus(200,b'')
        if p.startswith('/library/onDeck'): return s.raus(200,json.dumps({'MediaContainer':{'Metadata':wahl}}).encode())
        if p.startswith('/library/parts'): return s.raus(307,b'',x={'Location':base+p.split('?')[0]+'?X-Plex-Token='+tok})
        c,b=get(base+p,tok); s.raus(c or 502,b,'image/jpeg' if p.startswith('/photo') else 'application/json')
srv=http.server.ThreadingHTTPServer(('127.0.0.1',8099),P); threading.Thread(target=srv.serve_forever,daemon=True).start()
import subprocess
os.makedirs('/tmp/kt/.local/share/kiesel',exist_ok=True); open('/tmp/kt/.local/share/kiesel/plex','w').write('t')
laut={s:re.search(r'Mono: (\d+)',subprocess.run(['amixer','sget',s],capture_output=True,text=True).stdout)[1] for s in('Left Speaker','Right Speaker')}
for s in laut: subprocess.run(['amixer','-q','sset',s,'0'])
pid=subprocess.run(['pidof','kiesel'],capture_output=True,text=True).stdout.split()[0]
E1=dict(x.split('=',1) for x in open(f'/proc/{pid}/environ').read().split('\0') if '=' in x)
E1.update(HOME='/tmp/kt',XDG_DATA_HOME='/tmp/kt/.local/share',KIESEL_PLEX_TV='http://127.0.0.1:8099')
import signal; os.kill(int(pid),signal.SIGSTOP)
log=open('/tmp/kt/log','w'); k=subprocess.Popen(['/usr/local/bin/kiesel'],env=E1,stdout=log,stderr=log)
def cpu(): return sum(map(int,open('/proc/stat').readline().split()[1:4]))
def seit(n):
    log.flush(); z=[clean(l.strip()) for l in open('/tmp/kt/log') if l.startswith(('Film','Player','Plex','Video'))]; return z[n:]
try:
    time.sleep(24); tap(512,610); time.sleep(7); shot('/tmp/g9.png'); n=0
    if not any(x.startswith('/library/onDeck') for x in da): print('Testfassung ist nicht vorn, Abbruch'); WELCHE=[]
    def pos(): return next((int(urllib.parse.parse_qs(urllib.parse.urlparse(p).query)['time'][0]) for p in reversed(da) if p.startswith('/:/timeline')),0)
    for i in WELCHE:
        if i>=len(wahl): break
        print('Film',i,flush=True); tap([90,282,474,666][i%4],430); time.sleep(9)
        for w in PLAN:
            if w=='mess': a,t=cpu(),time.time(); time.sleep(8); print('  CPU %d %%'%((cpu()-a)/(time.time()-t)/2),flush=True)
            elif w=='bild': shot(f'/tmp/f{i}.png')
            elif w=='knoepfe': tap(384,500); time.sleep(.7); shot(f'/tmp/g{i}.png')
            elif w=='vor': tap(235,982); time.sleep(2.5)
            elif w=='zurueck': tap(60,982); time.sleep(2.5)
            elif w=='pause': tap(148,982); time.sleep(1.5)
            elif w=='warten': time.sleep(5)
            else: subprocess.run(['/usr/local/bin/rotate',w],capture_output=True); time.sleep(3); shot(f'/tmp/{w}.png')
        tap(384,500); time.sleep(.9); shot(f'/tmp/g{i}.png'); tap(60,926); time.sleep(3); z=seit(n); n+=len(z); print('  ',z,flush=True)
        if not any('stopped' in x for x in da[-6:]): print('   (nicht geschlossen)')
finally:
    k.terminate(); os.kill(int(pid),signal.SIGCONT); [subprocess.run(['amixer','-q','sset',s,v]) for s,v in laut.items()]; print('Lautstaerke wieder',laut)
