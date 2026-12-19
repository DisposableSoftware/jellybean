#! /usr/bin/env nix-shell
#! nix-shell -i python3 -p python3
"""A logging proxy in front of the real Jellyfin: real-proxy.py LISTEN_PORT TARGET_PORT DIR.
Writes each request to DIR/log ("METHOD path status"), each POST body to DIR/bodies, and
every JSON answer to DIR/answers/<n>-<METHOD>-<path>.json. Streams are passed through
with their Range header and not recorded. Flag file DIR/revoke makes every answer 401."""
import http.client, http.server, os, re, socketserver, sys, threading

listen, target, d = int(sys.argv[1]), int(sys.argv[2]), sys.argv[3]
os.makedirs(d + "/answers", exist_ok=True)
lock, n = threading.Lock(), [0]


class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, *a):
        pass

    def go(self):
        body = self.rfile.read(int(self.headers.get("Content-Length") or 0))
        if os.path.exists(d + "/revoke") and self.path != "/System/Info/Public":
            self.send_response(401)
            self.send_header("Content-Length", "0")
            self.end_headers()
            with lock:
                open(d + "/log", "a").write(f"{self.command} {self.path} 401(injected)\n")
            return
        c = http.client.HTTPConnection("127.0.0.1", target, timeout=120)
        hdrs = {k: v for k, v in self.headers.items() if k.lower() not in ("host", "connection", "accept-encoding")}
        c.request(self.command, self.path, body, hdrs)
        r = c.getresponse()
        ctype = r.getheader("Content-Type") or ""
        stream = "/stream" in self.path or ".ts" in self.path or ".mp4" in self.path
        self.send_response(r.status)
        for k, v in r.getheaders():
            if k.lower() not in ("transfer-encoding", "connection"):
                self.send_header(k, v)
        if stream or ("json" not in ctype and r.getheader("Content-Length") is None):
            self.send_header("Connection", "close")
            self.end_headers()
            self.close_connection = True
            try:
                while chunk := r.read(65536):
                    self.wfile.write(chunk)
            except OSError:
                pass
            data = b""
        else:
            data = r.read()
            if r.getheader("Content-Length") is None:
                self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        with lock:
            n[0] += 1
            open(d + "/log", "a").write(f"{self.command} {self.path} {r.status}\n")
            if body:
                open(d + "/bodies", "ab").write(self.path.encode() + b" " + body + b"\n")
            if "json" in ctype and data:
                name = re.sub(r"[^A-Za-z0-9]+", "_", self.command + self.path)[:80]
                open(f"{d}/answers/{n[0]:04d}-{name}.json", "wb").write(data)

    do_GET = do_POST = do_DELETE = do_PUT = go


class S(socketserver.ThreadingMixIn, http.server.HTTPServer):
    daemon_threads = True


open(d + "/port", "w").write(str(listen))
S(("127.0.0.1", listen), H).serve_forever()
