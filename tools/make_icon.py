"""Disegna l'icona di Palantir (la sfera veggente). Uso: python tools/make_icon.py"""
from PIL import Image, ImageDraw, ImageFilter, ImageChops

S = 1024
def disc(cx, cy, r):
    m = Image.new("L", (S, S), 0)
    ImageDraw.Draw(m).ellipse((cx - r, cy - r, cx + r, cy + r), fill=255)
    return m

ball = disc(512, 512, 470)
img = Image.new("RGBA", (S, S), (0, 0, 0, 0))
body = Image.new("RGB", (S, S), (10, 13, 28))

def glow(mask, color, blur, k=1.0):
    global body
    m = mask.filter(ImageFilter.GaussianBlur(blur)).point(lambda v: int(v * k))
    body = ImageChops.screen(body, Image.composite(Image.new("RGB", (S, S), color), Image.new("RGB", (S, S)), m))

glow(disc(512, 800, 300), (40, 70, 190), 130, 0.9)
glow(disc(512, 540, 250), (255, 96, 20), 95, 0.75)
eye = Image.new("L", (S, S), 0)
d = ImageDraw.Draw(eye)
# mandorla dell'occhio: intersezione di due cerchi
eye = ImageChops.multiply(disc(512, 812, 420), disc(512, 268 , 420))
glow(eye, (255, 150, 40), 26, 0.95)
glow(eye, (255, 196, 92), 6, 0.9)
body.paste((14, 8, 14), mask=ImageChops.multiply(disc(390, 540, 180), disc(634, 540, 180)).filter(ImageFilter.GaussianBlur(4)))
shine = Image.new("L", (S, S), 0)
ImageDraw.Draw(shine).ellipse((250, 90, 690, 300), fill=120)
glow(shine, (190, 210, 255), 45, 0.8)
rim = ImageChops.subtract(ball, disc(512, 512, 440))
glow(rim, (110, 140, 255), 12, 0.7)
img.paste(body, mask=ball)
img = img.resize((256, 256), Image.LANCZOS)
img.save("assets/palantir.png")
img.save("assets/palantir.ico", sizes=[(s, s) for s in (16, 20, 24, 32, 40, 48, 64, 128, 256)])
