"""Crea tools/campioni: un file piccolo per ogni formato che l'installer dichiara a Windows. Uso: make_campioni.py CARTELLA_JXR
I campioni stanno nel progetto, così la prova non dipende da ciò che è installato sulla macchina di prova.
Servono Pillow, pillow-heif, python-docx, python-pptx, openpyxl, reportlab, numpy, ffmpeg (con libjxl), ImageMagick e LibreOffice."""
import io, os, shutil, struct, subprocess, sys, tempfile
import numpy as np
from PIL import Image, ImageDraw, ImageFont
out = os.path.join(os.path.dirname(os.path.abspath(__file__)), "campioni")
os.makedirs(out, exist_ok=True)
P = lambda e: os.path.join(out, f"prova.{e}")
run = lambda *a: subprocess.run(a, check=True, stdout=subprocess.DEVNULL)

def scene(w, h, text):
    im = Image.new("RGB", (w, h)); d = ImageDraw.Draw(im)
    for y in range(h):
        t = y / h; d.line((0, y, w, y), fill=(int(20 + 220 * t), int(50 + 90 * t), int(120 - 60 * t)))
    d.ellipse((w * .62, h * .18, w * .62 + h * .25, h * .43), fill=(255, 220, 140))
    d.text((w * .05, h * .1), text, fill="white", font=ImageFont.load_default(size=h // 5)); return im

# ---- immagini, tutte di 320x200: la prova controlla la misura, così un'icona generica non passa per buona
S = lambda e: scene(320, 200, e.upper())
for e in ("jpg", "jpeg", "jfif"): S(e).save(P(e), "JPEG", quality=85)
for e in ("tif", "tiff"): S(e).save(P(e), "TIFF", compression="tiff_lzw")
for e in ("png", "bmp", "webp"): S(e).save(P(e))
for e in ("gif", "apng"):
    fr = [scene(320, 200, f"{e.upper()} {i}") for i in range(3)]
    fr[0].save(P(e), {"apng": "PNG"}.get(e, "GIF"), save_all=True, append_images=fr[1:], duration=200, loop=0)
import pillow_heif; pillow_heif.register_heif_opener()
for e in ("heic", "heif"): S(e).save(P(e), "HEIF", quality=70)
S("avif").save(P("avif"), quality=70)
S("tga").save(P("tga"), compression="tga_rle")
S("qoi").save(P("qoi"))
open(P("svg"), "w").write('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 200"><rect width="320" height="200" fill="#124"/><circle cx="230" cy="70" r="40" fill="#fa3"/><text x="20" y="60" font-size="40" font-family="Arial" fill="#fff">SVG</text></svg>')
with tempfile.TemporaryDirectory() as t:
    T = lambda n: os.path.join(t, n)
    for e, a in (("psd", []), ("dds", ["-define", "dds:compression=dxt1"])):
        S(e).save(T("a.png")); run("convert", T("a.png"), *a, P(e))
    S("jxl").save(T("a.png")); run("ffmpeg", "-y", "-loglevel", "error", "-i", T("a.png"), "-c:v", "libjxl", P("jxl"))
# HDR ed EXR contengono luce lineare: a video devono somigliare all'originale, non risultare scuri.
lin = lambda e: np.where((v := np.asarray(S(e), np.float32) / 255) <= .04045, v / 12.92, ((v + .055) / 1.055) ** 2.4)
v = lin("hdr"); m = v.max(2); f, x = np.frexp(np.maximum(m, 1e-9)); k = (f * 256 / np.maximum(m, 1e-9))[..., None]
open(P("hdr"), "wb").write(b"#?RADIANCE\nFORMAT=32-bit_rle_rgbe\n\n-Y 200 +X 320\n" + np.dstack([(v * k).astype(np.uint8), (x + 128).astype(np.uint8)]).tobytes())
v = lin("exr").astype("<f2"); s = lambda n, t, b: n + b"\0" + t + b"\0" + struct.pack("<I", len(b)) + b
box = struct.pack("<4i", 0, 0, 319, 199)
h = b"\x76\x2f\x31\x01" + struct.pack("<I", 2) + s(b"channels", b"chlist", b"".join(c + b"\0" + struct.pack("<IIII", 1, 0, 1, 1) for c in (b"B", b"G", b"R")) + b"\0") \
    + s(b"compression", b"compression", b"\0") + s(b"dataWindow", b"box2i", box) + s(b"displayWindow", b"box2i", box) + s(b"lineOrder", b"lineOrder", b"\0") \
    + s(b"pixelAspectRatio", b"float", struct.pack("<f", 1)) + s(b"screenWindowCenter", b"v2f", struct.pack("<2f", 0, 0)) + s(b"screenWindowWidth", b"float", struct.pack("<f", 1)) + b"\0"
n = 320 * 3 * 2; o = len(h) + 200 * 8
open(P("exr"), "wb").write(h + b"".join(struct.pack("<Q", o + y * (n + 8)) for y in range(200)) + b"".join(struct.pack("<2I", y, n) + v[y, :, ::-1].T.tobytes() for y in range(200)))
# JPEG XR non ha programmi liberi che lo creino: è un campione di prova del progetto imagecodecs (BSD).
shutil.copy(os.path.join(sys.argv[1], "fixedpoint.jxr"), P("jxr"))
# RAW simulati: TIFF con orientamento e anteprima JPEG incorporata, come li scrivono le fotocamere.
for e in "raw cr2 cr3 nef nrw arw dng orf rw2 raf pef srw".split():
    j = io.BytesIO(); scene(1200, 800, e.upper()).save(j, "JPEG", quality=60)
    open(P(e), "wb").write(b"II*\0\x08\0\0\0\x01\0" + struct.pack("<HHII", 274, 3, 1, 1) + b"\0" * 500 + j.getvalue())

# ---- video e audio, con i codec tipici di ciascun formato
ff = lambda *a: run("ffmpeg", "-y", "-loglevel", "error", "-f", "lavfi", "-i", "testsrc2=s=352x288:r=25:d=3", "-f", "lavfi", "-i", "sine=440:r=44100:d=3", *a)
h264 = ["-c:v", "libx264", "-pix_fmt", "yuv420p"]
for e in ("mp4", "m4v"): ff(*h264, "-c:a", "aac", "-f", "mp4", P(e))
ff("-c:v", "mjpeg", "-c:a", "pcm_s16le", P("mov"))
ff("-c:v", "mpeg4", "-c:a", "libmp3lame", P("avi"))
ff(*h264, "-c:a", "ac3", P("mkv"))
ff("-c:v", "libvpx-vp9", "-c:a", "libopus", P("webm"))
ff("-c:v", "wmv2", "-c:a", "wmav2", P("wmv"))
ff("-c:v", "flv", "-c:a", "libmp3lame", P("flv"))
ff("-c:v", "mpeg1video", "-c:a", "mp2", P("mpg"))
ff("-c:v", "mpeg2video", "-c:a", "mp2", P("mpeg"))
for e in ("mts", "m2ts"): ff(*h264, "-c:a", "ac3", "-ar", "48000", "-f", "mpegts", "-mpegts_m2ts_mode", "1", P(e))
ff("-c:v", "h263", "-c:a", "aac", P("3gp"))
ff("-c:v", "libtheora", "-c:a", "libvorbis", P("ogv"))
ff("-c:v", "mpeg2video", "-c:a", "ac3", "-ar", "48000", "-f", "vob", P("vob"))
for e, c in dict(mp3="libmp3lame", wav="pcm_s16le", flac="flac", m4a="aac", aac="aac", ogg="libvorbis", opus="libopus", wma="wmav2", aiff="pcm_s16be", aif="pcm_s16be").items():
    run("ffmpeg", "-y", "-loglevel", "error", "-f", "lavfi", "-i", "sine=440:r=44100:d=3", "-c:a", c, *(["-f", "aiff"] if e == "aif" else []), P(e))

# ---- documenti: i formati di Office attuali creati da Python, gli altri da LibreOffice
from reportlab.pdfgen import canvas
c = canvas.Canvas(P("pdf"), pagesize=(320, 200)); c.setFont("Helvetica-Bold", 30); c.drawString(20, 120, "PDF"); c.save()
import docx, openpyxl, pptx
d = docx.Document(); d.add_heading("Documento di prova", 1); d.add_paragraph("Perché la città è così lontana? "); d.save(P("docx"))
w = openpyxl.Workbook(); s = w.active
for i in range(9): s.append([f"Articolo {i}", i * 3, 1.5 + i / 4])
w.save(P("xlsx"))
p = pptx.Presentation(); s = p.slides.add_slide(p.slide_layouts[0]); s.shapes.title.text = "Presentazione di prova"; s.placeholders[1].text = "Perché la città è così lontana?"; p.save(P("pptx"))
for a, l in (("docx", "doc odt rtf"), ("xlsx", "xls ods"), ("pptx", "ppt odp")):
    for e in l.split(): run("soffice", "--headless", "--convert-to", e, "--outdir", out, P(a))
testi = dict(csv="Nome;Città\nAnna;Forlì\n", txt="Perché la città è così lontana?\n", log="12:00 avvio\n12:01 fine\n", md="# Titolo\n\nTesto\n", json='{"nome": "prova"}\n', xml="<?xml version=\"1.0\"?>\n<prova>testo</prova>\n")
for e, x in testi.items(): open(P(e), "w", encoding="utf-8").write(x)
