"""Prova una tantum con file veri: RAW di fotocamere (raw.pixls.us, CC0) e campioni di KDE."""
import base64, collections, concurrent.futures as cf, glob, io, json, os, re, shutil, subprocess, sys, tarfile, urllib.parse, urllib.request
from PIL import Image, ImageDraw
g = sys.argv[1]; root = os.getcwd(); out = os.path.join(root, "ver"); m = os.path.join(out, "media"); os.makedirs(m)
UA = {"User-Agent": "Mozilla/5.0"}
get = lambda u, t=120: urllib.request.urlopen(urllib.request.Request(u, headers=UA), timeout=t)
files = []
if g == "kde":
    b = get("http://archive.ubuntu.com/ubuntu/pool/universe/k/kf6-kimageformats/kf6-kimageformats_6.30.0.orig.tar.xz").read()
    for t in tarfile.open(fileobj=io.BytesIO(b)):
        e = t.name.rsplit(".", 1)[-1].lower()
        if "autotests/read" in t.name and t.isfile() and e in "jxl jxr psd exr hdr dds tga qoi avif heic heif tif jpg".split():
            files.append((t.name, os.path.join(m, e + "-" + os.path.basename(t.name))))
    z = tarfile.open(fileobj=io.BytesIO(b))
    for n, f in files: open(f, "wb").write(z.extractfile(n).read())
    files = sorted(f for _, f in files)
else:
    urls = []
    for tent in range(3):
        try:
            s = get("https://raw.pixls.us/json/getrepository.php?set=all", 25).read().decode("utf-8", "replace").replace("\\/", "/")
            print("catalogo", len(s), s[:500]); urls = re.findall(r"https?://raw\.pixls\.us/(?:getfile\.php|data)/[^'\"<>\\]+", s); break
        except Exception as x: print("pixls:", x)
    if not urls:
        seen, todo = set(), ["http://www.rawsamples.ch/index.php/en/"]
        while todo and len(seen) < 60:
            p = todo.pop(0)
            if p in seen: continue
            seen.add(p)
            try: t = get(p, 20).read().decode("utf-8", "replace")
            except Exception as x: print("rawsamples:", p, x); continue
            for h in re.findall(r"href=[\"']([^\"'#]+)", t):
                h = urllib.parse.urljoin(p, h)
                if re.search(r"\.(raw|cr2|cr3|nef|nrw|arw|dng|orf|rw2|raf|pef|srw)$", h, re.I): urls.append(h)
                elif "rawsamples.ch/index.php" in h and "/en" in h: todo.append(h)
        print("pagine", len(seen))
    urls = sorted(set(urls))
    print(len(urls), urls[:3])
    by = collections.defaultdict(lambda: collections.defaultdict(list))
    for u in urls:
        n = urllib.parse.unquote(u.rsplit("/", 1)[-1]); e = n.rsplit(".", 1)[-1].lower()
        by[e][" ".join(n.split()[:2 if e != "dng" else 1])].append((u, n))
    print({e: sum(map(len, v.values())) for e, v in by.items()})
    pick = []
    for e in "raw cr2 cr3 nef nrw arw dng orf rw2 raf pef srw".split():
        gr = [v for _, v in sorted(by[e].items())]; k = 0; got = []
        allf = [x for v in gr for x in v]; lim = 26 if e in ("dng", "raw") else 20 if e in ("orf", "arw") else 2
        if e in ("dng", "raw"):
            for r in range(99):
                got += [v[r] for v in gr if r < len(v)]
        else: got = [allf[int(i * len(allf) / lim)] for i in range(min(lim, len(allf)))]
        pick += [(e, *x) for x in got[:lim]]
    def dl(x):
        i, (e, u, n) = x
        try:
            r = get(urllib.parse.quote(urllib.parse.unquote(u), safe=":/?=&"), 60)
            if int(r.headers.get("Content-Length") or 0) > 70e6: return None
            f = os.path.join(m, f"{e}-{i:03}-" + re.sub(r"[^\w. -]", "_", n)[-60:]); open(f, "wb").write(r.read()); return f
        except Exception as x: print("scarico", n, x)
    with cf.ThreadPoolExecutor(8) as p: files = sorted(f for f in p.map(dl, enumerate(pick)) if f)
print("campioni", len(files))
L = ["size 640 480"]
for i, f in enumerate(files): L += [f"open {f}", "mark", "ready", "log", "wait 120", f"shot {out}\\{i:03}.png"]
s = os.path.join(out, "s.txt"); open(s, "w", encoding="utf-8").write("\n".join(L + ["quit"]))
env = dict(os.environ, PALANTIR_SCRIPT=s, APPDATA=os.path.join(out, "ad"))
try: print("uscita", subprocess.run([root + r"\target\debug\palantir.exe", files[0]], env=env, timeout=900).returncode)
except subprocess.TimeoutExpired: print("TEMPO SCADUTO")
for l in open(s + ".log", encoding="utf-8"):
    l = re.split(r" \| (?:vedi|Some\()", l.strip())[0]; print(l.replace(m + "\\", "").replace("| rot 0 | avviso None ", ""))
C, R, W, H = 8, 7, 200, 160
for k in range(0, len(files), C * R):
    sh = Image.new("RGB", (C * W, R * H))
    for i, f in enumerate(files[k:k + C * R]):
        try: im = Image.open(f"{out}\\{k + i:03}.png").convert("RGB").crop((0, 30, 640, 450))
        except Exception: continue
        im.thumbnail((W - 4, H - 16)); x, y = i % C * W, i // C * H; sh.paste(im, (x, y + 13)); ImageDraw.Draw(sh).text((x, y), os.path.basename(f)[:33], fill="yellow")
    b = io.BytesIO(); sh.save(b, "JPEG", quality=70); t = base64.b64encode(b.getvalue()).decode()
    for j in range(0, len(t), 4000): print(f"PROVINO{k // (C * R)} {t[j:j + 4000]}")
