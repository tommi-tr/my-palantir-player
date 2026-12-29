"""Riduce le schermate a pochi fogli di provini e li scrive nel registro (base64), per guardarli da remoto."""
import base64, glob, io, sys
from PIL import Image
f = sorted(glob.glob(sys.argv[1] + "/*.png"))
W, H, C, R = 1000, 700, 2, 3
for n in range(0, len(f), C * R):
    s = Image.new("RGB", (W * C, H * R))
    for i, p in enumerate(f[n:n + C * R]):
        im = Image.open(p).convert("RGB")
        im.thumbnail((W, H), Image.LANCZOS)
        s.paste(im, (i % C * W, i // C * H))
    b = io.BytesIO()
    s.save(b, "JPEG", quality=72)
    t = base64.b64encode(b.getvalue()).decode()
    print("::group::provini")
    for k in range(0, len(t), 4000):
        print(f"PROVINO{n // (C * R)} {t[k:k + 4000]}")
    print("::endgroup::")
