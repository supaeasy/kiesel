"""Nachgebauter Plex-Server fuer Tests: python3 plex_mock.py PORT ORDNER
ORDNER enthaelt v.mkv (Film) und a.mp3 (Musik). Umrechnen lehnt er ab, wie der echte Server."""
import http.server, json, os, sys, urllib.parse as up
PORT, DIR = int(sys.argv[1]), sys.argv[2]
polls = 0
def meta(k, t, title, **kw):
    return dict(ratingKey=str(k), key=f"/library/metadata/{k}" + ("/children" if t in ("show", "season", "artist", "album") else ""),
                type=t, title=title, thumb="/thumb", duration=20000, Media=[{"Part": [{"key": "/v.mkv" if t in ("movie", "episode") else "/a.mp3"}]}], **kw)
class H(http.server.BaseHTTPRequestHandler):
    def log_message(self, *a): pass
    def out(self, body, typ="application/json", code=200):
        if not isinstance(body, bytes): body = json.dumps(body).encode()
        self.send_response(code); self.send_header("Content-Type", typ); self.send_header("Content-Length", str(len(body))); self.end_headers(); self.wfile.write(body)
    def do_POST(self): print("POST", self.path, flush=True); self.out({"id": 42, "code": "K7QX", "authToken": None}, code=201)
    def do_GET(self):
        global polls
        u = up.urlparse(self.path); q = up.parse_qs(u.query); p = u.path
        print("GET", self.path, flush=True)
        box = lambda k, l: self.out({"MediaContainer": {k: l}})
        if p == "/api/v2/pins/42": polls += 1; return self.out({"authToken": "konto" if polls > 1 else None})
        if p == "/api/v2/resources":
            return self.out([{"name": "NAS", "provides": "server", "accessToken": "geheim", "connections": [
                {"uri": "http://127.0.0.1:9", "local": True, "relay": False}, {"uri": f"http://127.0.0.1:{PORT}", "local": True, "relay": False}]}])
        if "geheim" not in (self.headers.get("X-Plex-Token"), q.get("X-Plex-Token", [""])[0]):
            return self.out({}, code=401)
        if p == "/library/sections": return box("Directory", [{"key": str(i), "type": t, "title": n} for i, (t, n) in enumerate([("movie", "Filme"), ("show", "Serien"), ("artist", "Musik")], 1)])
        if p == "/library/onDeck": return box("Metadata", [meta(5, "episode", "Der Anfang", grandparentTitle="Testserie", parentIndex=1, index=1, viewOffset=8000)])
        if p == "/library/sections/1/all": return box("Metadata", [meta(100 + i, "movie", f"Film mit längerem Namen {i}", year=2000 + i) for i in range(30)])
        if p == "/library/sections/3/all": return box("Metadata", [meta(300, "artist", "Bobo")])
        if p == "/library/metadata/300/children": return box("Metadata", [meta(301, "album", "Album", parentTitle="Bobo")])
        if p == "/library/metadata/301/children": return box("Metadata", [meta(310 + i, "track", f"Titel {i}", grandparentTitle="Bobo") for i in range(3)])
        if p.startswith("/photo"): return self.out(open(DIR + "/p.jpg", "rb").read(), "image/jpeg")
        if "transcode/universal" in p: return self.out({}, code=400)
        f = os.path.join(DIR, os.path.basename(p))
        if os.path.isfile(f):
            b = open(f, "rb").read(); r = self.headers.get("Range", "")
            if not r: return self.out(b, "application/octet-stream")
            a, _, z = r.split("=")[1].partition("-"); a = int(a); z = min(int(z or len(b) - 1), len(b) - 1)
            self.send_response(206); self.send_header("Content-Range", f"bytes {a}-{z}/{len(b)}"); self.send_header("Content-Length", str(z - a + 1)); self.end_headers()
            try: self.wfile.write(b[a:z + 1])
            except OSError: pass
            return
        self.out({}, code=200 if p.startswith(("/identity", "/:/timeline")) else 404)
http.server.ThreadingHTTPServer(("127.0.0.1", PORT), H).serve_forever()
