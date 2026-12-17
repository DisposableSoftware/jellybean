#! /usr/bin/env nix-shell
#! nix-shell -i python3 -p python3
"""A Jellyfin stand-in for the manual checks. Usage: fake-jellyfin.py DIR [CERT KEY]
With a certificate and key it serves https.
Writes its port to DIR/port and each request line to DIR/log. Quick Connect stays
pending until DIR/approve exists. The password sign-in takes jellyfan / secret. Quick
Connect is off when DIR/no-qc exists. A session counts as ended
when DIR/expire exists."""
import http.server, json, os, sys

d = sys.argv[1]
AUTH = {"AccessToken": "TOK", "User": {"Id": "U1", "Name": "jellyfan"}}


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
