#! /usr/bin/env nix-shell
#! nix-shell -i python3 -p python3
"""A Jellyfin stand-in for the manual checks. Usage: fake-jellyfin.py DIR [CERT KEY]
With a certificate and key it serves https.
Writes its port to DIR/port and each request line to DIR/log. Quick Connect stays
pending until DIR/approve exists. The password sign-in takes jellyfan / secret. Quick
Connect is off when DIR/no-qc exists. A session counts as ended
when DIR/expire exists. DIR/resume-progress gives the Continue Watching items a saved position. DIR/slow-items delays /Items by 3 s, DIR/empty-items makes it list nothing. DIR/long-overview gives every item a 40-paragraph overview; DIR/chapters-overview gives every item a podcast overview with an all-caps first line, quotes, blank lines and a chapter list of timestamps. Playback: PlaybackInfo answers with one direct-play source (two audio
and two subtitle streams) for the file DIR/video.mkv, which /Videos/<id>/stream serves with
byte ranges for any item (404 while DIR/hide-video exists); DIR/fail-playback makes PlaybackInfo answer 500. Search matches titles, series and episodes by name. Two series, s1 (two seasons) and s2 (one),\nhave seasons and episodes; /UserPlayedItems keeps DIR/played-<id> (500 while DIR/fail-played). A /Stopped report saves its\nposition in DIR/pos-<id>, and the item then carries it as UserData. Every POST body goes to
DIR/bodies, one line each. DIR/count holds the number of titles a library has (default 18; with a count, every ninth title has no poster and every eleventh a square one; paged with
startIndex and limit), DIR/latency the milliseconds every answer waits, DIR/poster-latency the same for posters. DIR/boxset adds a BoxSet, box1, first in the plain library list (it holds six titles); sort, filters and name ranges work with DIR/count; POST /UserItems/<id>/UserData writes DIR/removed-<id>, which takes the item out of Continue Watching. DIR/extra-rows makes Next Up and Latest answer with titles.
More Like This (`GL-106` to `GL-109`): GET /Items/<id>/Similar answers 12 items (nine movies, the series s2, two more movies; DIR/similar holds a mode: empty, error (500), or self: the item itself, a Person, an episode, a repeated movie and an Audio item among two good ones).
People (`GL-100` to `GL-103`): items answer GET /Items/<id> with a People list (a producer, an actor with a long role, a writer and a director, two with no image; t6 has none), DIR/many-cast makes it 40 people; person ids (pd1 director, pw1 writer, pa1 to pa3 actors, pp1 producer, pm0.. the long cast) answer GET /Items/<id> as a Person (birth, place, overview; DIR/long-bio makes the overview 40 paragraphs); GET /Items?personIds= pages their titles (pa1 has 130, pp1 none), newest first.
DIR/bodies, one line each. Faults for streaming (flag files in DIR): slow-first-byte (2 s before the stream starts), throttle (about 300 KB/s),
Remote subtitles (`PLAY-14` to `PLAY-17`): RemoteSearch answers three results (flags: no-subtitle-mgmt and non-admin change /Users/Me Policy; no-provider answers an empty list, search-403 and search-fail refuse, download-fail refuses the download; slow-refresh keeps the new file out of the first PlaybackInfo after a download; save-off turns SaveSubtitlesWithMedia off in /Library/VirtualFolders). A download adds an external stream (index 5, ...) to PlaybackInfo and serves it at its DeliveryUrl.
drop-now (a stream request is cut at once and a running one at its next chunk; remove the file to let streams through), transcode (PlaybackInfo
answers with a TranscodingUrl for the HLS files in DIR/hls/; it also does when the request caps MaxStreamingBitrate below video.mkv's bitrate).
"""
import functools, http.server, json, os, re, struct, sys, time, urllib.parse, zlib

d = d_dir = sys.argv[1]
AUTH = {"AccessToken": "TOK", "User": {"Id": "U1", "Name": "jellyfan"}}

TITLES = [("Alien", 1979, 119), ("Blade Runner", 1982, 117), ("Casablanca", 1942, 102),
          ("Dune", 2021, 155), ("Everything Everywhere", 2022, 139), ("Fargo", 1996, 98),
          ("Gattaca", 1997, 106), ("Heat", 1995, 170), ("Inception", 2010, 148),
          ("Jaws", 1975, 124), ("Kes", 1969, 110), ("Leon", 1994, 110),
          ("Metropolis", 1927, 150), ("Nosferatu", 1922, 94), ("Oldboy", 2003, 120),
          ("Parasite", 2019, 132), ("Quiz Show", 1994, 133), ("Ran", 1985, 160)]
SERIES = {"s1": ("Severance", [("sea11", "Season 1", [("e11", "Good News", 1), ("e12", "Half Loop", 2), ("e13", "In Perpetuity", 3)]),
                                      ("sea12", "Season 2", [("e21", "Hello Ms Cobel", 1), ("e22", "Goodbye Mrs Selvig", 2)])]),
          "s2": ("Tracker", [("sea21", "Season 1", [("e31", "Pilot", 1), ("e32", "Second", 2)])]),
          # s3: one season, overview and people; s4: no overview, no backdrop, no people; s5: no seasons;
          # s6: two seasons, the first with ten episodes (long titles, no overview, no picture, watched, partial)
          "s3": ("I Kill the Bear", [("sea31", "Season 1", [("e41", "The Hunt Begins", 1), ("e42", "Claws", 2), ("e43", "Winter Sleep", 3)])]),
          "s4": ("Quiet Show", [("sea41", "Season 1", [("e51", "Only One", 1)])]),
          "s5": ("Empty Series", []),
          "s6": ("Ten Episodes", [("sea61", "Season 6", [
              ("e61", "A Quick One, While He's Away", 1), ("e62", "Intermediate Disaster Recovery Planning", 2),
              ("e63", "Good Damage", 3), ("e64", "Sunk Costs and the Long Road Home to Nowhere in Particular", 4),
              ("e65", "Xerox of a Xerox of a Xerox", 5), ("e66", "The Horny Unicorn", 6), ("e67", "Angela", 7),
              ("e68", "The View from Halfway Down", 8), ("e69", "Nice While It Lasted", 9), ("e70", "Epilogue", 10)]),
              ("sea62", "Season 7", [("e71", "Bonus", 1)])])}
EP_X = {"e62": {"ov": "A very long overview of an episode. " * 30}, "e63": {"played": True},
        "e64": {"ov": "", "img": False}, "e65": {"pos": 300_000_000}, "e66": {"ov": "", "played": True},
        "e67": {"img": False}, "e51": {"ov": ""}}


def shown():
    return {k: v for k, v in SERIES.items() if k in ("s1", "s2") or os.path.exists(os.path.join(d_dir, "more-series"))}


def episode(sid, n_season, e):
    series, seasons = SERIES[sid]
    ep = item(e[0], e[1], mins=2, kind="Episode")
    x = EP_X.get(e[0], {})
    if x.get("img") is False:
        ep.pop("ImageTags", None)
    if "ov" in x:
        ep["Overview"] = x["ov"]
    ep.update({"SeriesId": sid, "SeriesName": series, "ParentIndexNumber": n_season, "IndexNumber": e[2],
               "PremiereDate": "2021-0%d-%02dT00:00:00.0000000Z" % (n_season, e[2] % 28 + 1)})
    if "UserData" not in ep and x.get("played"):
        ep["UserData"] = {"PlaybackPositionTicks": 0, "Played": True}
    elif "UserData" not in ep and x.get("pos"):
        ep["UserData"] = {"PlaybackPositionTicks": x["pos"], "Played": False}
    return ep


def all_episodes(sid):
    return [episode(sid, n + 1, e) for n, (_, _, eps) in enumerate(SERIES[sid][1]) for e in eps]


PEOPLE = {"pd1": ("Ridley Scott", True, "1937-11-30", "South Shields, England", 18),
          "pw1": ("Dan O'Bannon", False, "1946-09-30", "St. Louis, Missouri, USA", 5),
          "pa1": ("Sigourney Weaver", True, "1949-10-08", "New York City, New York, USA", 130),
          "pa2": ("Tom Skerritt", False, None, "", 3),
          "pa3": ("Veronica Cartwright Of A Name That Is Far Too Long For One Line", True, "1949-04-20", "Bristol, England", 1),
          "pp1": ("Gordon Carroll", False, "1928-01-01", "", 0)}
for n in range(40):
    PEOPLE["pm%d" % n] = ("Cast Member %02d" % n, n % 2 == 0, None, "", n % 4)
BIO = "She is known for many roles, and this is a few sentences of her life so the page has text to show. "


def person_item(i):
    name, img, born, place, _ = PEOPLE[i]
    bio = (BIO * 3) if not os.path.exists(os.path.join(d_dir, "long-bio")) else ("A long paragraph of the biography of " + name + ". " + BIO * 4 + "\n\n") * 40
    p = {"Id": i, "Name": name, "Type": "Person", "Overview": bio, "IsFolder": False}
    if born:
        p["PremiereDate"] = born + "T00:00:00.0000000Z"
    if i == "pw1":
        p["EndDate"] = "2009-12-17T00:00:00.0000000Z"
    if place:
        p["ProductionLocations"] = [place]
    if img:
        p["ImageTags"] = {"Primary": "tag"}
    return p


def people_of(i):
    if i in ("t6", "s4", "s5"):
        return []
    if os.path.exists(os.path.join(d_dir, "many-cast")):
        return [{"Id": "pm%d" % n, "Name": PEOPLE["pm%d" % n][0], "Type": "Actor" if n else "Director",
                 "Role": "Role number %d of the long cast" % n if n % 3 else "",
                 **({"PrimaryImageTag": "tag"} if PEOPLE["pm%d" % n][1] else {})} for n in range(40)]
    def entry(pid, kind, role=""):
        e = {"Id": pid, "Name": PEOPLE[pid][0], "Type": kind}
        if role:
            e["Role"] = role
        if PEOPLE[pid][1]:
            e["PrimaryImageTag"] = "tag"
        return e
    return [entry("pp1", "Producer"), entry("pa1", "Actor", "Ripley"), entry("pa2", "Actor", "Dallas"),
            entry("pa3", "Actor", "Lambert, a role with a name far too long for the card"),
            entry("pw1", "Writer"), entry("pd1", "Director"), entry("pd1", "Writer")]


def person_titles(pid):
    total = PEOPLE[pid][4]
    out = []
    for n in range(total):
        t, y, m = TITLES[n % len(TITLES)]
        out.append((n, t if total <= len(TITLES) else "%s %03d" % (t, n), y, m))
    out.sort(key=lambda e: (e[2], e[1].lower()), reverse=True)
    return out


NO_BACKDROP = {"t2", "t5", "s4"}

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


CHAPTERS = ("ACTION BUTTON PICTURES PRESENTS LOS ANGELES NOIRE\n\n\"Boy that steak has seen better days.\"\n\n. . . And we can commit disrespect in our griefs!\n\n"
            + "".join("%02d:%02d:%02d - %s\n" % (n * 1370 // 3600, n * 1370 // 60 % 60, n * 1370 % 60, t) for n, t in enumerate(
                ["Overture", "Introduction", "Act one", "Episode #7", "Episode #8", "Episode #9", "Episode #10", "Epilogue", "Credits", "Outtakes"] * 4)))


def item(i, name, year=None, mins=None, folder=False, poster=True, kind="Movie"):
    d = {"Id": i, "Name": name, "IsFolder": folder, "Type": kind,
         "Overview": (CHAPTERS if os.path.exists(os.path.join(d_dir, "chapters-overview")) else ("A film, " + name + ", told in a few sentences so the page has something to show.\n\n") * 40 if os.path.exists(os.path.join(d_dir, "long-overview")) else ("A film, " + name + ", told in a few sentences so the page has something to show. ") * 3)}
    if year:
        d["ProductionYear"] = year
    if mins:
        d["RunTimeTicks"] = mins * 600_000_000
    if poster:
        d["ImageTags"] = {"Primary": "tag"}
    if kind in ("Movie", "Series") and i not in NO_BACKDROP:
        d["BackdropImageTags"] = ["tag"]
        d["OfficialRating"] = ["PG-13", "R", "PG"][sum(i.encode()) % 3]
    if kind == "Episode":
        d["ParentBackdropImageTags"] = ["tag"]
        d["ParentBackdropItemId"] = "t3"
    if i == "s4":
        d["Overview"] = ""
    pos = os.path.join(d_dir, "pos-" + i)
    if os.path.exists(os.path.join(d_dir, "played-" + i)):
        d["UserData"] = {"PlaybackPositionTicks": 0, "Played": True}
    elif os.path.exists(pos):
        ticks = int(open(pos).read())
        d["UserData"] = {"PlaybackPositionTicks": 0 if ticks > 0.9 * (mins or 1) * 600_000_000 else ticks,
                         "Played": ticks > 0.9 * (mins or 1) * 600_000_000}
    return d



def knob(name):
    try:
        with open(os.path.join(d, name)) as f:
            return f.read().strip()
    except OSError:
        return ""


class H(http.server.BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"  # keep-alive, as Jellyfin answers: ffmpeg only reconnects a cut body then

    def reply(self, status, body=None):
        data = json.dumps(body).encode() if body is not None else b""
        self.send_response(status)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def serve_video(self):
        path = os.path.join(d, "video.mkv")
        if not os.path.exists(path) or os.path.exists(os.path.join(d, "hide-video")):
            self.reply(404)
            return
        size = os.path.getsize(path)
        start, end, status = 0, size - 1, 200
        m = re.match(r"bytes=(\d*)-(\d*)", self.headers.get("Range", ""))
        if m:
            status = 206
            if m.group(1):
                start = int(m.group(1))
                end = int(m.group(2)) if m.group(2) else size - 1
            else:
                start = max(size - int(m.group(2)), 0)
        end = min(end, size - 1)
        flag = lambda n: os.path.exists(os.path.join(d, n))
        if flag("drop-now"):
            self.close_connection = True
            return
        if flag("slow-first-byte"):
            time.sleep(2)
        self.send_response(status)
        self.send_header("Content-Type", "video/x-matroska")
        self.send_header("Accept-Ranges", "bytes")
        self.send_header("Content-Length", str(end - start + 1))
        if status == 206:
            self.send_header("Content-Range", f"bytes {start}-{end}/{size}")
        self.end_headers()
        try:
            with open(path, "rb") as f:
                f.seek(start)
                left = end - start + 1
                while left > 0:
                    if flag("drop-now"):
                        self.close_connection = True
                        return
                    if flag("throttle"):
                        time.sleep(0.1)
                    chunk = f.read(min(32768 if flag("throttle") else 65536, left))
                    if not chunk:
                        break
                    self.wfile.write(chunk)
                    left -= len(chunk)
        except (BrokenPipeError, ConnectionResetError):
            pass

    def serve_hls(self, p):
        path = os.path.join(d, "hls", os.path.basename(p))
        if not os.path.isfile(path):
            self.reply(404)
            return
        data = open(path, "rb").read()
        self.send_response(200)
        self.send_header("Content-Type", "application/vnd.apple.mpegurl" if path.endswith(".m3u8") else "video/mp2t")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def handle_any(self):
        n = int(self.headers.get("Content-Length") or 0)
        body = self.rfile.read(n).decode() if n else ""
        with open(os.path.join(d, "log"), "a") as f:
            f.write(f"{self.command} {self.path} {self.headers.get('Authorization', '')}\n")
        if self.command == "POST" and body:
            with open(os.path.join(d, "bodies"), "a") as f:
                f.write(f"{self.path} {body}\n")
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
            policy = {"EnableSubtitleManagement": not os.path.exists(os.path.join(d, "no-subtitle-mgmt")),
                      "IsAdministrator": not os.path.exists(os.path.join(d, "non-admin"))}
            self.reply(200 if ok else 401, {"Policy": policy} if ok else None)
        elif p == "/UserViews":
            self.reply(200, {"Items": [item("lib%d" % n, name, folder=True, poster=(n == 0)) for n, (name, _) in enumerate(LIBS)], "TotalRecordCount": len(LIBS)})
        elif p == "/UserItems/Resume":
            if os.path.exists(os.path.join(d, "no-resume")):
                self.reply(200, {"Items": [], "TotalRecordCount": 0})
            else:
                items = [item("t%d" % n, t, y, m) for n, (t, y, m) in enumerate(TITLES[:4])
                         if not os.path.exists(os.path.join(d, "removed-t%d" % n)) and not os.path.exists(os.path.join(d, "played-t%d" % n))]
                for n, it in enumerate(items):
                    if "UserData" not in it and os.path.exists(os.path.join(d, "resume-progress")):
                        it["UserData"] = {"PlaybackPositionTicks": it["RunTimeTicks"] * (n + 1) // 6, "Played": False}
                self.reply(200, {"Items": items, "TotalRecordCount": 4})
        elif p == "/Shows/NextUp":
            self.reply(200, {"Items": [item("t%d" % n, t, y, m) for n, (t, y, m) in enumerate(TITLES[4:7], 4)] if os.path.exists(os.path.join(d, "extra-rows")) else [], "TotalRecordCount": 3})
        elif p == "/Items/Latest":
            self.reply(200, [item("t%d" % n, t, y, m) for n, (t, y, m) in enumerate(TITLES[8:14], 8)] if os.path.exists(os.path.join(d, "extra-rows")) else [])
        elif p == "/Items":
            if os.path.exists(os.path.join(d, "slow-items")):
                time.sleep(3)
            if os.path.exists(os.path.join(d, "empty-items")):
                self.reply(200, {"Items": [], "TotalRecordCount": 0})
            elif os.path.exists(os.path.join(d, "fail-items")):
                self.reply(500)
            elif "personIds=" in self.path:
                q = urllib.parse.parse_qs(urllib.parse.urlparse(self.path).query)
                pid = q["personIds"][0]
                names = person_titles(pid) if pid in PEOPLE else []
                start = int(q.get("startIndex", ["0"])[0])
                limit = int(q.get("limit", ["100"])[0])
                items = [item("t%d" % n, name, y, m) for n, name, y, m in names[start:start + limit]]
                self.reply(200, {"Items": items, "TotalRecordCount": len(names), "StartIndex": start})
            elif "searchTerm=" in self.path:
                term = urllib.parse.unquote(self.path.split("searchTerm=")[1].split("&")[0]).lower()
                found = [item("t%d" % n, t, y, m) for n, (t, y, m) in enumerate(TITLES) if term in t.lower()]
                found += [item(i, v[0], folder=True, kind="Series") for i, v in shown().items() if term in v[0].lower()]
                found += [e for sid in shown() for e in all_episodes(sid) if term in e["Name"].lower() or term in SERIES[sid][0].lower()]
                self.reply(200, {"Items": found[:60], "TotalRecordCount": len(found)})
            elif "ids=" in self.path:
                i = self.path.split("ids=")[1].split("&")[0]
                found = [e for sid in SERIES for e in all_episodes(sid) if e["Id"] == i]
                if found:
                    self.reply(200, {"Items": found, "TotalRecordCount": 1})
                elif i in SERIES:
                    self.reply(200, {"Items": [item(i, SERIES[i][0], folder=True, kind="Series")], "TotalRecordCount": 1})
                else:
                    t, y, m = TITLES[int(i[1:]) % len(TITLES)]
                    self.reply(200, {"Items": [item(i, t, y, m)], "TotalRecordCount": 1})
            elif "parentId=box1" in self.path:
                found = [item("t%d" % n, t, y, m) for n, (t, y, m) in enumerate(TITLES[:6])]
                self.reply(200, {"Items": found, "TotalRecordCount": len(found)})
            elif knob("count"):
                q = urllib.parse.parse_qs(urllib.parse.urlparse(self.path).query)
                total = int(knob("count"))
                start = int(q.get("startIndex", ["0"])[0])
                limit = int(q.get("limit", [str(total)])[0])
                names = []
                for n in range(total):
                    t, y, m = TITLES[n % len(TITLES)]
                    names.append((n, "%s %05d" % (t, n), y, m))
                if "filters" in q:
                    if q["filters"][0] == "IsUnplayed":
                        names = [e for e in names if not os.path.exists(os.path.join(d, "played-t%d" % e[0]))]
                    else:
                        names = [e for e in names if e[0] % 7 == 0]
                if "nameStartsWithOrGreater" in q:
                    names = [e for e in names if e[1].lower() >= q["nameStartsWithOrGreater"][0].lower()]
                if "nameLessThan" in q:
                    names = [e for e in names if e[1].lower() < q["nameLessThan"][0].lower()]
                key = {"SortName": lambda e: e[1].lower(), "DateCreated": lambda e: (e[0], e[1]),
                       "ProductionYear": lambda e: (e[2], e[1].lower()), "CommunityRating": lambda e: (e[3], e[1].lower())}
                sort_by = q.get("sortBy", ["SortName"])[0].split(",")[0]
                names.sort(key=key[sort_by], reverse=q.get("sortOrder", ["Ascending"])[0] == "Descending")
                items = [item("t%d" % n, name, y, m, poster=(n % 9 != 4)) for n, name, y, m in names[start:start + limit]]
                self.reply(200, {"Items": items, "TotalRecordCount": len(names), "StartIndex": start})
            else:
                items = [item("t%d" % n, t, y, m) for n, (t, y, m) in enumerate(TITLES)]
                items += [item(i, v[0], folder=True, kind="Series") for i, v in shown().items()]
                if os.path.exists(os.path.join(d, "boxset")):
                    items.insert(0, item("box1", "Space Collection", folder=True, kind="BoxSet"))
                self.reply(200, {"Items": items, "TotalRecordCount": len(items)})
        elif p.startswith("/Shows/") and p.endswith("/Seasons"):
            sid = p.split("/")[2]
            seasons = [dict(item(sid_, name, folder=True, kind="Season"), IndexNumber=n + 1)
                       for n, (sid_, name, _) in enumerate(SERIES[sid][1])]
            self.reply(200, {"Items": seasons, "TotalRecordCount": len(seasons)})
        elif p.startswith("/Shows/") and p.endswith("/Episodes"):
            sid = p.split("/")[2]
            eps = all_episodes(sid)
            if "seasonId=" in self.path:
                want = self.path.split("seasonId=")[1].split("&")[0]
                ids = [e[0] for sid_, _, es in SERIES[sid][1] if sid_ == want for e in es]
                eps = [e for e in eps if e["Id"] in ids]
            self.reply(200, {"Items": eps, "TotalRecordCount": len(eps)})
        elif p.startswith("/UserItems/") and p.endswith("/UserData"):
            open(os.path.join(d, "removed-" + p.split("/")[2]), "w").close()
            self.reply(200, {})
        elif p.startswith("/UserPlayedItems/"):
            i = p.split("/")[2]
            flag = os.path.join(d, "played-" + i)
            if os.path.exists(os.path.join(d, "fail-played")):
                self.reply(500)
                return
            if self.command == "POST":
                open(flag, "w").close()
            elif os.path.exists(flag):
                os.remove(flag)
            self.reply(200, {})
        elif re.fullmatch(r"/Items/[^/]+/Similar", p):
            i = p.split("/")[2]
            mode = knob("similar")
            if mode == "error":
                self.reply(500)
                return
            if mode == "empty":
                self.reply(200, {"Items": [], "TotalRecordCount": 0})
                return
            movies = [item("t%d" % n, t, y, m) for n, (t, y, m) in enumerate(TITLES) if "t%d" % n != i][:12]
            if mode == "self":
                me = item(i, "Itself", 2000, 100, kind="Series" if i in SERIES else "Movie")
                items = [me, person_item("pa1"), all_episodes("s1")[0], movies[0], movies[0], movies[1], dict(movies[2], Type="Audio")]
            else:
                items = movies[:9] + [item("s2", SERIES["s2"][0], folder=True, kind="Series") if i != "s2" else movies[9]] + movies[9:11]
            self.reply(200, {"Items": items, "TotalRecordCount": len(items)})
        elif re.fullmatch(r"/Items/[^/]+", p):
            i = p.split("/")[2]
            if i in PEOPLE:
                self.reply(200, person_item(i))
            else:
                found = [e for sid in SERIES for e in all_episodes(sid) if e["Id"] == i]
                if found:
                    it = found[0]
                elif i in SERIES:
                    it = item(i, SERIES[i][0], folder=True, kind="Series")
                else:
                    t, y, m = TITLES[int(i[1:]) % len(TITLES)]
                    it = item(i, t, y, m)
                it["People"] = people_of(i)
                self.reply(200, it)
        elif p.startswith("/Items/") and p.endswith("/Images/Primary"):
            n = sum(p.encode()) % 7
            tid = p.split("/")[2]
            odd = tid.startswith("t") and tid[1:].isdigit() and int(tid[1:]) % 11 == 3
            body = png(60 + n * 25, 70 + (n * 53) % 120, 120 + (n * 31) % 100, *((320, 180) if "/Items/e" in p else (300, 300) if odd else (200, 300)))
            self.send_response(200)
            self.send_header("Content-Type", "image/png")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif p.startswith("/Items/") and "/RemoteSearch/Subtitles/" in p:
            parts = p.split("/")
            if self.command == "GET":
                if os.path.exists(os.path.join(d, "search-403")):
                    self.reply(403)
                elif os.path.exists(os.path.join(d, "search-fail")):
                    self.reply(500)
                elif os.path.exists(os.path.join(d, "no-provider")):
                    self.reply(200, [])
                else:
                    lang = parts[-1]
                    self.reply(200, [
                        {"Id": "os-%s-%d" % (lang, n), "Name": name, "ProviderName": "OpenSubtitles", "Format": "srt",
                         "ThreeLetterISOLanguageName": lang, "CommunityRating": rating, "DownloadCount": dl,
                         "HearingImpaired": hi, "IsHashMatch": n == 1}
                        for n, (name, rating, dl, hi) in enumerate([
                            ("Alien.1979.REMASTERED.1080p.BluRay", 8.5, 12040, False),
                            ("Alien (1979) Director's Cut SDH", 7.2, 530, True),
                            ("Alien.1979.720p.WEB", 0, 0, False)], 1)])
            elif os.path.exists(os.path.join(d, "download-fail")):
                self.reply(500)
            else:
                with open(os.path.join(d, "downloaded"), "a") as f:
                    f.write(parts[-1].split("-")[1] + "\n")
                for flag in ("skipped",):
                    if os.path.exists(os.path.join(d, flag)):
                        os.remove(os.path.join(d, flag))
                self.reply(204)
        elif p == "/Library/VirtualFolders":
            on = not os.path.exists(os.path.join(d, "save-off"))
            self.reply(200, [{"Name": "Movies", "Locations": ["/media/movies"],
                              "LibraryOptions": {"SaveSubtitlesWithMedia": on}}])
        elif p.startswith("/Videos/") and "/Subtitles/" in p and p.endswith("/Stream.srt"):
            lines = []
            for i in range(120):
                lines.append("%d\n00:%02d:%02d,000 --> 00:%02d:%02d,900\nDownloaded subtitle line\n\n" % (i, i // 60, i % 60, i // 60, i % 60))
            data = "".join(lines).encode()
            self.send_response(200)
            self.send_header("Content-Type", "application/x-subrip")
            self.send_header("Content-Length", str(len(data)))
            self.end_headers()
            self.wfile.write(data)
        elif p.startswith("/Items/") and p.endswith("/PlaybackInfo"):
            if os.path.exists(os.path.join(d, "fail-playback")):
                self.reply(500)
                return
            i = p.split("/")[2]
            req = json.loads(body or "{}")
            video = os.path.join(d, "video.mkv")
            bps = os.path.getsize(video) * 8 // 120 if os.path.exists(video) else 0
            cap = req.get("MaxStreamingBitrate") or 0
            xcode = os.path.exists(os.path.join(d, "transcode")) or (0 < cap < bps)
            extra = []
            got = os.path.join(d, "downloaded")
            if os.path.exists(got):
                if os.path.exists(os.path.join(d, "slow-refresh")) and not os.path.exists(os.path.join(d, "skipped")):
                    open(os.path.join(d, "skipped"), "w").close()
                else:
                    for n, lang in enumerate(open(got).read().split()):
                        extra.append({"Index": 5 + n, "Type": "Subtitle", "Language": lang, "Codec": "srt", "IsExternal": True,
                                      "DeliveryMethod": "External",
                                      "DeliveryUrl": "/Videos/%s/ms-%s/Subtitles/%d/0/Stream.srt" % (i, i, 5 + n)})
            self.reply(200, {"PlaySessionId": "PS1", "MediaSources": [{
                "Id": "ms-" + i, "Path": "/media/movies/Alien (1979)/Alien.mkv", "SupportsDirectPlay": not xcode, "SupportsDirectStream": not xcode,
                "SupportsTranscoding": True,
                **({"TranscodingUrl": "/videos/%s/master.m3u8?MediaSourceId=ms-%s&PlaySessionId=PS1" % (i, i),
                    "TranscodingSubProtocol": "hls"} if xcode else {}),
                "DefaultAudioStreamIndex": 1, "DefaultSubtitleStreamIndex": -1,
                "MediaStreams": [
                    {"Index": 0, "Type": "Video", "Codec": "h264"},
                    {"Index": 1, "Type": "Audio", "Language": "eng", "Codec": "aac", "Channels": 2, "IsDefault": True},
                    {"Index": 2, "Type": "Audio", "Language": "fra", "Codec": "aac", "Channels": 2},
                    {"Index": 3, "Type": "Subtitle", "Language": "eng", "Codec": "subrip"},
                    {"Index": 4, "Type": "Subtitle", "Language": "fra", "Codec": "subrip"}] + extra}]})
        elif p.startswith("/videos/") and (p.endswith(".m3u8") or p.endswith(".ts")):
            self.serve_hls(p)
        elif p.startswith("/Videos/") and p.endswith("/stream"):
            self.serve_video()
        elif p.startswith("/Sessions/Playing"):
            if p.endswith("/Stopped"):
                b = json.loads(body or "{}")
                with open(os.path.join(d, "pos-" + b.get("ItemId", "x")), "w") as f:
                    f.write(str(b.get("PositionTicks", 0)))
            self.reply(204)
        elif p.startswith("/Items/") and p.endswith("/Images/Backdrop"):
            n = sum(p.encode()) % 7
            body = png(40 + n * 20, 50 + (n * 37) % 100, 90 + (n * 29) % 120, 640, 360)
            self.send_response(200)
            self.send_header("Content-Type", "image/png")
            self.send_header("Content-Length", str(len(body)))
            self.end_headers()
            self.wfile.write(body)
        elif p == "/Sessions/Logout":
            self.reply(204)
        else:
            self.reply(404)

    do_GET = do_POST = do_DELETE = handle_any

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


def discovery_responder(port):
    # `Who is JellyfinServer?` on a loopback UDP port (the app's JELLYBEAN_DISCOVERY_TARGET);
    # the port goes to DIR/udp-port. Answers the way a real server does (ACCT-6).
    import socket, threading

    u = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    u.bind(("127.0.0.1", 0))
    with open(os.path.join(d, "udp-port"), "w") as f:
        f.write(str(u.getsockname()[1]))

    def loop():
        while True:
            data, addr = u.recvfrom(1024)
            if data.strip() == b"Who is JellyfinServer?":
                reply = {"Id": "fake1", "Name": "Fake Jelly", "Address": "http://127.0.0.1:%d" % port}
                u.sendto(json.dumps(reply).encode(), addr)

    threading.Thread(target=loop, daemon=True).start()


discovery_responder(s.server_address[1])
s.serve_forever()
