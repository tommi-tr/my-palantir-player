"""Disegna l'icona di Palantir: la sfera veggente con l'occhio di fuoco.

Uso, dalla radice del progetto: python tools/make_icon.py  (richiede numpy e Pillow)
"""
import numpy as np
from PIL import Image, ImageFilter

S = 1024
C = S / 2
yy, xx = np.mgrid[0:S, 0:S].astype(np.float32)

def noise(cell,seed):
    r=np.random.default_rng(seed)
    n=S//cell+3
    g=Image.fromarray((r.random((n,n))*255).astype(np.float32),mode="F")
    g=g.resize((n*cell,n*cell),Image.BICUBIC)
    return np.asarray(g,np.float32)[cell:cell+S,cell:cell+S]/255
def fbm(cell,seed,oct=5):
    a=0;w=1;t=0
    for i in range(oct):
        c=max(1,cell>>i); a=a+noise(c,seed+i*13)*w; t+=w; w*=0.55
    return a/t
def sample(img,x,y):
    x=np.clip(x,0,S-1.001); y=np.clip(y,0,S-1.001)
    x0=x.astype(int); y0=y.astype(int); fx=x-x0; fy=y-y0
    if img.ndim==3: fx=fx[...,None]; fy=fy[...,None]
    return (img[y0,x0]*(1-fx)*(1-fy)+img[y0,x0+1]*fx*(1-fy)+img[y0+1,x0]*(1-fx)*fy+img[y0+1,x0+1]*fx*fy)
def warp(img,amt,cell,seed):
    return sample(img, xx+(fbm(cell,seed)-.5)*2*amt, yy+(fbm(cell,seed+99)-.5)*2*amt)
def blur(a,r):
    return np.asarray(Image.fromarray((np.clip(a,0,1)*255).astype(np.uint8)).filter(ImageFilter.GaussianBlur(r)),np.float32)/255
def smooth(e0,e1,v):
    t=np.clip((v-e0)/(e1-e0),0,1); return t*t*(3-2*t)
def rad(cx=C,cy=C): return np.hypot(xx-cx,yy-cy)
def disc(r,cx=C,cy=C,soft=1.5): return smooth(r+soft,r-soft,rad(cx,cy))
def almond(w,h,cx=C,cy=C,soft=1.5):
    R=(w*w+h*h)/(2*h); d=R-h
    return disc(R,cx,cy+d,soft)*disc(R,cx,cy-d,soft)
def pupil(w,h,cx=C,cy=C,soft=1.5):
    R=(w*w+h*h)/(2*w); d=R-w
    return disc(R,cx+d,cy,soft)*disc(R,cx-d,cy,soft)
def col(c): return np.array(c,np.float32)/255
def mix(a,b,m):
    if not isinstance(b,np.ndarray) or b.ndim==1: b=col(b)
    return a+(b-a)*np.clip(m,0,1)[...,None]
def screen(a,c,m): return 1-(1-a)*(1-col(c)*np.clip(m,0,1)[...,None])
def ramp(v,stops):
    p=[s[0] for s in stops]
    return np.dstack([np.interp(v,p,[s[1][i]/255 for s in stops]) for i in range(3)]).astype(np.float32)
def rgba(rgb,a):
    return Image.fromarray((np.dstack([np.clip(rgb,0,1),np.clip(a,0,1)])*255+.5).astype(np.uint8),"RGBA")


def sfera():
    r=rad(); t=np.arctan2(yy-C,xx-C); R=478
    n=fbm(220,41,6); n2=fbm(90,57,5)
    swirl=t+r/190
    sx=C+np.cos(swirl)*r; sy=C+np.sin(swirl)*r
    smoke=sample(fbm(170,61,6),sx,sy)
    img=ramp(np.clip(r/R,0,1),[(0,(30,14,30)),(.6,(10,10,24)),(.88,(8,10,22)),(1,(34,48,84))])
    img=screen(img,(60,84,150),smooth(.45,.8,smoke)*.55*smooth(.25,.8,r/R))
    body=almond(372,170,soft=34)
    fire=warp(body,100,110,71); fire=warp(fire,44,34,72)
    halo=blur(fire,48)
    img=screen(img,(190,40,8),halo*1.05)
    nz=fbm(48,75,5); u=np.arctan2(yy-C,xx-C)+np.pi; rr=100+np.hypot(xx-C,(yy-C)*1.7)*.45
    wr=smooth(2*np.pi-.6,2*np.pi,u)
    flow=sample(nz,C+u*150,rr)*(1-wr)+sample(nz,C+(u-2*np.pi)*150,rr)*wr
    heat=np.clip(fire*(0.22+0.72*warp(almond(330,160,soft=140),50,60,73))*(0.25+1.0*n2+0.9*flow),0,1)
    hot=ramp(heat,[(0,(0,0,0)),(.25,(130,18,4)),(.5,(232,82,8)),(.74,(255,160,28)),(1,(255,226,140))])
    img=1-(1-img)*(1-hot*smooth(0,.3,heat)[...,None])
    p=warp(pupil(48,176,soft=5),9,30,91)
    img=screen(img,(255,200,90),blur(p,18)*(1-p)*1.0)
    img=mix(img,(8,2,6),p)
    # vetro
    img=img*(1-.55*smooth(.72,1.0,r/R))[...,None]
    rim=smooth(.9,.995,r/R)*disc(R)
    img=screen(img,(130,165,255),rim*smooth(-200,420,(yy-C)+(xx-C)*.4)*.8)
    sp=disc(150,350,250,soft=4)*(1-disc(230,420,350,soft=40))
    img=screen(img,(215,230,255),blur(sp,7)*.85)
    img=screen(img,(255,255,255),disc(20,300,250,soft=8))
    return rgba(img,disc(R))


img = sfera().resize((256, 256), Image.LANCZOS)
img.save("assets/palantir.png")
img.save("assets/palantir.ico", sizes=[(s, s) for s in (16, 20, 24, 32, 40, 48, 64, 128, 256)])
