"""Crea una cartella con un file per ogni formato, per le prove. Uso: make_samples.py CARTELLA
Servono Pillow, pillow-heif, python-docx, python-pptx, openpyxl, reportlab; ffmpeg e ImageMagick se presenti."""
import io, os, shutil, struct, subprocess, sys
from PIL import Image, ImageDraw, ImageFont
out = sys.argv[1]; os.makedirs(out, exist_ok=True); P = lambda n: os.path.join(out, n)

def scene(w, h, text):
    im = Image.new("RGB", (w, h)); d = ImageDraw.Draw(im)
    for y in range(h):
        t = y / h; d.line((0, y, w, y), fill=(int(20 + 220 * t), int(50 + 90 * t), int(120 - 60 * t)))
    d.ellipse((w * .62, h * .18, w * .62 + h * .25, h * .43), fill=(255, 220, 140))
    d.polygon([(0, h), (w * .3, h * .45), (w * .55, h)], fill=(30, 35, 60)); d.polygon([(w * .35, h), (w * .7, h * .55), (w, h)], fill=(20, 24, 45))
    f = ImageFont.load_default(size=h // 12); d.text((w * .05, h * .06), text, fill="white", font=f); return im

big = scene(6000, 4000, "JPEG 24 MP")
th = io.BytesIO(); big.resize((160, 107)).save(th, "JPEG")
big.save(P("01 foto grande.jpg"), quality=92)
ex = Image.Exif(); ex[274] = 6; ex[271] = "Fotocamera"; ex[272] = "Modello X"
scene(1200, 1600, "Verticale").transpose(Image.ROTATE_90).save(P("02 ruotata.jpeg"), exif=ex, quality=90)
a = scene(800, 600, "PNG alfa").convert("RGBA"); m = Image.new("L", a.size, 0); ImageDraw.Draw(m).rounded_rectangle((20, 20, 780, 580), 90, fill=255); a.putalpha(m); a.save(P("03 trasparente.png"))
fr = []
for i in range(12):
    f = scene(480, 320, f"GIF {i}"); ImageDraw.Draw(f).rectangle((i * 35, 250, i * 35 + 60, 300), fill="red"); fr.append(f)
fr[0].save(P("04 animata.gif"), save_all=True, append_images=fr[1:], duration=120, loop=0)
fr[0].save(P("05 animata.webp"), save_all=True, append_images=fr[1:], duration=120, loop=0)
scene(1600, 900, "BMP").save(P("06 immagine.bmp"))
fr[0].save(P("07 pagine.tiff"), save_all=True, append_images=fr[1:3])
scene(256, 256, "ICO").save(P("08 icona.ico"))
try:
    import pillow_heif; pillow_heif.register_heif_opener()
    scene(4032, 3024, "HEIC 12 MP").save(P("09 iphone.heic"), quality=80); scene(1600, 1200, "AVIF").save(P("10 nuova.avif"), quality=70)
except Exception as e: print("heif:", e)
open(P("11 disegno.svg"), "w").write('<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 300 200"><rect width="300" height="200" rx="20" fill="#124"/><circle cx="150" cy="100" r="60" fill="#fa3"/><text x="150" y="108" font-size="24" font-family="Arial" text-anchor="middle" fill="#fff">SVG</text></svg>')
# RAW simulato: TIFF con orientamento e anteprima JPEG incorporata, come nei NEF/ARW.
j = io.BytesIO(); scene(3000, 2000, "RAW").save(j, "JPEG", quality=90)
open(P("12 scatto.nef"), "wb").write(b"II*\0\x08\0\0\0\x01\0" + struct.pack("<HHII", 274, 3, 1, 1) + b"\0" * 5000 + j.getvalue())
if shutil.which("convert") or shutil.which("magick"):
    subprocess.run([shutil.which("magick") or "convert", P("06 immagine.bmp"), P("13 livelli.psd")])
open(P("14 vuoto rotto.jpg"), "wb").write(b"non sono un jpeg")
if shutil.which("ffmpeg"):
    ff = lambda *a: subprocess.run(["ffmpeg", "-y", "-loglevel", "error", *a])
    src = ["-f", "lavfi", "-i", "testsrc2=s=1280x720:r=30:d=6", "-f", "lavfi", "-i", "sine=440:d=6"]
    ff(*src, "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", P("20 filmato #1.mp4"))
    ff(*src, "-c:v", "libx265", "-pix_fmt", "yuv420p", "-tag:v", "hvc1", "-c:a", "aac", "-shortest", P("21 iphone hevc.mov"))
    ff("-display_rotation", "90", "-i", P("20 filmato #1.mp4"), "-c", "copy", P("22 verticale.mp4"))
    ff(*src, "-c:v", "libvpx-vp9", "-deadline", "realtime", "-cpu-used", "8", "-c:a", "libopus", "-shortest", P("23 web.webm"))
    ff(*src, "-c:v", "flv", "-c:a", "libmp3lame", "-ar", "44100", "-shortest", P("24 vecchio.flv"))
    ff(*src, "-c:v", "libx264", "-pix_fmt", "yuv420p", "-c:a", "aac", "-shortest", P("25 film.mkv"))
    ff("-f", "lavfi", "-i", "testsrc2=s=3840x2160:r=60:d=4", "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", P("26 quattro kappa.mp4"))
    scene(600, 600, "Cover").save("/tmp/cover.jpg" if os.name != "nt" else P("cover.tmp.jpg"))
    cov = "/tmp/cover.jpg" if os.name != "nt" else P("cover.tmp.jpg")
    ff("-f", "lavfi", "-i", "sine=330:d=8", "-i", cov, "-map", "0", "-map", "1", "-c:a", "libmp3lame", "-disposition:v", "attached_pic", "-metadata", "title=La Compagnia", "-metadata", "artist=Howard", "-metadata", "album=Terra di Mezzo", P("30 brano.mp3"))
    if os.name == "nt": os.remove(cov)
    ff("-f", "lavfi", "-i", "sine=330:d=3", P("31 suono.wav")); ff("-f", "lavfi", "-i", "sine=330:d=3", "-c:a", "flac", P("32 suono.flac"))
from reportlab.pdfgen import canvas
from reportlab.lib.pagesizes import A4
c = canvas.Canvas(P("40 documento.pdf"), pagesize=A4)
for i in range(1, 6):
    c.setFont("Helvetica-Bold", 30); c.drawString(70, 750, f"Documento PDF, pagina {i}"); c.setFont("Helvetica", 12)
    for k in range(35): c.drawString(70, 700 - k * 17, f"Riga {k + 1}: il quadro d'insieme va visto per intero, a colpo d'occhio.")
    c.showPage()
c.save()
import docx
from docx.shared import Pt, RGBColor, Cm
from docx.enum.text import WD_ALIGN_PARAGRAPH
d = docx.Document(); d.add_heading("Relazione di prova", 0); d.add_heading("Capitolo primo", 1)
p = d.add_paragraph("Testo normale con "); p.add_run("grassetto").bold = True; p.add_run(", "); p.add_run("corsivo").italic = True; r = p.add_run(" e colore."); r.font.color.rgb = RGBColor(200, 30, 30)
p = d.add_paragraph("Paragrafo giustificato. " + "Lorem ipsum dolor sit amet, consectetur adipiscing elit. " * 6); p.alignment = WD_ALIGN_PARAGRAPH.JUSTIFY
for t in ("Primo punto", "Secondo punto"): d.add_paragraph(t, style="List Bullet")
for t in ("Uno", "Due", "Tre"): d.add_paragraph(t, style="List Number")
t = d.add_table(rows=3, cols=3, style="Table Grid")
for i, row in enumerate(t.rows):
    for k, cell in enumerate(row.cells): cell.text = f"Cella {i + 1}.{k + 1}"
b = io.BytesIO(); scene(800, 500, "Immagine").save(b, "PNG"); b.seek(0); d.add_picture(b, width=Cm(9))
d.add_heading("Capitolo secondo", 1)
for i in range(14): d.add_paragraph("Il documento prosegue su più pagine senza perdere il filo del discorso. " * 5)
d.save(P("41 relazione.docx"))
import openpyxl, datetime
w = openpyxl.Workbook(); s = w.active; s.title = "Vendite"; s.append(["Data", "Prodotto", "Quantità", "Prezzo", "Totale"])
for i in range(120): s.append([datetime.date(2026, 1, 1) + datetime.timedelta(i), f"Articolo {i}", i * 3, 1.5 + i / 4, i * 3 * (1.5 + i / 4)])
w.create_sheet("Note").append(["Un secondo foglio"]); w.save(P("42 bilancio.xlsx"))
from pptx import Presentation
from pptx.util import Inches, Pt as PPt
from pptx.dml.color import RGBColor as PC
from pptx.enum.shapes import MSO_SHAPE
pr = Presentation(); s = pr.slides.add_slide(pr.slide_layouts[0]); s.shapes.title.text = "Il viaggio dell'Anello"; s.placeholders[1].text = "Presentazione di prova"
s = pr.slides.add_slide(pr.slide_layouts[1]); s.shapes.title.text = "Tappe"; tf = s.placeholders[1].text_frame; tf.text = "Contea"
for t, l in (("Gran Burrone", 0), ("Consiglio di Elrond", 1), ("Moria", 0)): q = tf.add_paragraph(); q.text = t; q.level = l
s = pr.slides.add_slide(pr.slide_layouts[5]); s.shapes.title.text = "Forme e immagini"; b.seek(0); s.shapes.add_picture(b, Inches(.6), Inches(2), width=Inches(4))
for i, k in enumerate((MSO_SHAPE.ROUNDED_RECTANGLE, MSO_SHAPE.OVAL, MSO_SHAPE.RIGHT_ARROW)):
    x = s.shapes.add_shape(k, Inches(5.2), Inches(1.9 + i * 1.6), Inches(3), Inches(1.3)); x.text = ["Rettangolo", "Ovale", "Freccia"][i]; x.fill.solid(); x.fill.fore_color.rgb = PC(40 + 70 * i, 90, 200 - 60 * i)
pr.save(P("43 presentazione.pptx"))
open(P("44 dati.csv"), "w", encoding="utf-8").write("Nome;Città;Anni\n" + "".join(f"Persona {i};\"Minas; Tirith\";{20 + i}\n" for i in range(60)))
open(P("45 appunti.txt"), "w", encoding="utf-8").write("".join(f"Riga {i}: perché la città è così lontana? Tutto ciò che è oro non brilla.\n" for i in range(1, 900)))
open(P("46 vecchio.txt"), "wb").write("Perché è così — già".encode("cp1252"))
open(P("47 ricco.rtf"), "w").write(r"{\rtf1\ansi{\fonttbl\f0\fswiss Arial;}\f0\fs40 Testo \b RTF\b0 di prova\par}")
open(P("50 archivio.zip"), "wb").write(b"PK\5\6" + b"\0" * 18)
