#! /usr/bin/env nix-shell
#! nix-shell -i python3 -p python3
"""A Jellyfin stand-in for the manual checks. Usage: fake-jellyfin.py DIR [CERT KEY]
With a certificate and key it serves https.
Writes its port to DIR/port and each request line to DIR/log. Quick Connect stays
pending until DIR/approve exists. The password sign-in takes jellyfan / secret. Quick
Connect is off when DIR/no-qc exists. A session counts as ended
when DIR/expire exists. DIR/count holds the number of titles a library has (default 18),
DIR/latency the milliseconds every answer waits and DIR/poster-latency the same for posters."""
import functools, http.server, json, os, struct, sys, time, urllib.parse, zlib

d = sys.argv[1]
AUTH = {"AccessToken": "TOK", "User": {"Id": "U1", "Name": "jellyfan"}}

TITLES = [("Alien", 1979, 119), ("Blade Runner", 1982, 117), ("Casablanca", 1942, 102),
          ("Dune", 2021, 155), ("Everything Everywhere", 2022, 139), ("Fargo", 1996, 98),
          ("Gattaca", 1997, 106), ("Heat", 1995, 170), ("Inception", 2010, 148),
          ("Jaws", 1975, 124), ("Kes", 1969, 110), ("Leon", 1994, 110),
          ("Metropolis", 1927, 150), ("Nosferatu", 1922, 94), ("Oldboy", 2003, 120),
          ("Parasite", 2019, 132), ("Quiz Show", 1994, 133), ("Ran", 1985, 160)]
LIBS = [("Movies", "movies"), ("Shows", "tvshows"), ("Music", "music")]


@functools.lru_cache(maxsize=None)
def png(r, g, b, w=400, h=600):
    # A flat poster with lighter bands, as a valid PNG.
    rows = b""
    for y in range(h):
        k = 40 if (y // 30) % 2 == 0 else 0
        rows += b"\x00" + bytes([min(r + k, 255), min(g + k, 255), min(b + k, 255)]) * w

    def chunk(t, d):
        c = struct.pack(">I", len(d)) + t + d
        return c + struct.pack(">I", zlib.crc32(t + d) & 0xFFFFFFFF)

    return (b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", w, h, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows)) + chunk(b"IEND", b""))


def item(i, name, year=None, mins=None, folder=False, poster=True):
    d = {"Id": i, "Name": name, "IsFolder": folder,
         "Overview": ("A film, " + name + ", told in a few sentences so the page has something to show. ") * 3}
    if year:
        d["ProductionYear"] = year
    if mins:
        d["RunTimeTicks"] = mins * 600_000_000
    if poster:
        d["ImageTags"] = {"Primary": "tag"}
    return d



def knob(name):
    try:
        with open(os.path.join(d, name)) as f:
            return f.read().strip()
    except OSError:
        return ""


class H(http.server.BaseHTTPRequestHandler):
    def reply(self, status, body=None):
        data = json.dumps(body).encode() if body is not None else b""
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def handle_any(self):
        n = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(n).decode() if n else ""
        with open(os.path.join(d, "log"), "a") as f:
            f.write(f"{self.command} {self.path} {self.headers.get('Authorization', '')}\n")
        p = self.path.split("?")[0]
        pause = knob("poster-latency" if p.endswith("/Images/Primary") else "latency")
        if pause:
            time.sleep(int(pause) / 1000)
        if p == "/System/Info/Public":
            self.reply(200, {"Id": "fake1", "ServerName": "Fake Jelly"})
        elif p == "/QuickConnect/Enabled":
            self.reply(200, not os.path.exists(os.path.join(d, "no-qc")))
        elif p == "/QuickConnect/Initiate":
            self.reply(200, {"Code": "123456", "Secret": "s"})
        elif p == "/QuickConnect/Connect":
            self.reply(200, {"Authenticated": os.path.exists(os.path.join(d, "approve"))})
        elif p == "/Users/AuthenticateWithQuickConnect":
            self.reply(200, AUTH)
        elif p == "/Users/AuthenticateByName":
            b = json.loads(body or "{}")
            ok = b.get("Username") == "jellyfan" and b.get("Pw") == "secret"
            self.reply(200 if ok else 401, AUTH if ok else None)
        elif p == "/Users/Me":
            ok = 'Token="TOK"' in self.headers.get("Authorization", "") and not os.path.exists(os.path.join(d, "expire"))
            self.reply(200 if ok else 401, {} if ok else None)
        elif p == "/UserViews":
            self.reply(200, {"Items": [item("lib%d" % n, name, folder=True, poster=(n == 0)) for n, (name, _) in enumerate(LIBS)], "TotalRecordCount": len(LIBS)})
        elif p == "/UserItems/Resume":
            if os.path.exists(os.path.join(d, "no-resume")):
                self.reply(200, {"Items": [], "TotalRecordCount": 0})
            else:
                self.reply(200, {"Items": [item("t%d" % n, t, y, m) for n, (t, y, m) in enumerate(TITLES[:4])], "TotalRecordCount": 4})
        elif p == "/Shows/NextUp":
            self.reply(200, {"Items": [item("t%d" % n, t, y, m) for n, (t, y, m) in enumerate(TITLES[4:7], 4)], "TotalRecordCount": 3})
        elif p == "/Items/Latest":
            self.reply(200, [item("t%d" % n, t, y, m) for n, (t, y, m) in enumerate(TITLES[8:14], 8)])
        elif p == "/Items":
            if os.path.exists(os.path.join(d, "fail-items")):
                self.reply(500)
            else:
                q = urllib.parse.parse_qs(urllib.parse.urlparse(self.path).query)
                count = knob("count")
                total = int(count) if count else len(TITLES)
                start = int(q.get("startIndex", ["0"])[0])
                limit = int(q.get("limit", [str(total)])[0])
                items = []
                for n in range(start, min(total, start + limit)):
                    t, y, m = TITLES[n % len(TITLES)]
                    items.append(item("t%d" % n, "%s %05d" % (t, n) if count else t, y, m))
                self.reply(200, {"Items": items, "TotalRecordCount": total, "StartIndex": start})
        elif p.startswith("/Items/") and p.endswith("/Images/Primary"):
            n = sum(p.encode()) % 7
            body = png(60 + n * 25, 70 + (n * 53) % 120, 120 + (n * 31) % 100)
            self.send_response(200)
            self.send_header("Content-Type", "image/png")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif p == "/Sessions/Logout":
            self.reply(204)
        else:
            self.reply(404)

    do_GET = do_POST = handle_any

    def log_message(self, *a):
        pass


s = http.server.ThreadingHTTPServer(("127.0.0.1", 0), H)
if len(sys.argv) > 3:
    import ssl

    ctx = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    ctx.load_cert_chain(sys.argv[2], sys.argv[3])
    s.socket = ctx.wrap_socket(s.socket, server_side=True)
with open(os.path.join(d, "port"), "w") as f:
    f.write(str(s.server_address[1]))
s.serve_forever()
