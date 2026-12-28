# Draws the pictures and videos and plays the music of the demo account: python3 generate.py <folder>
import numpy as np, sys
from PIL import Image, ImageDraw, ImageFilter
import tempfile
OUT=sys.argv[1]; TMP=tempfile.mkdtemp()
def noise(rng,n,oct=6,start=2):
    x=np.linspace(0,1,n); y=np.zeros(n); a=1.0; f=start
    for _ in range(oct):
        p=rng.random(f+2); y+=a*np.interp(x*f,np.arange(f+2),p); a*=.5; f*=2
    return (y-y.min())/(y.max()-y.min())
def lerp(a,b,t): return np.array(a)[None,:]*(1-t)+np.array(b)[None,:]*t
SKIES=[((255,170,110),(70,60,130)),((190,225,250),(60,130,210)),((255,205,170),(240,110,130)),((20,30,70),(5,8,25)),((245,235,210),(130,180,190)),((255,150,90),(120,40,90)),((205,230,215),(90,150,160)),((250,215,140),(210,110,60))]
HILLS=[(48,42,80),(30,80,110),(110,45,80),(12,18,42),(50,95,90),(60,20,55),(35,85,75),(110,55,35)]
def land(seed,w,h,k):
    rng=np.random.default_rng(seed); low,top=SKIES[k%8]
    t=np.linspace(1,0,h)[:,None]**1.1; img=np.repeat(lerp(low,top,t)[:,None,:],w,1).astype(float)
    yy,xx=np.mgrid[0:h,0:w]; cx,cy,r=w*rng.uniform(.2,.8),h*rng.uniform(.18,.42),min(w,h)*rng.uniform(.05,.09)
    d=np.hypot(xx-cx,yy-cy); img+=np.clip(1-d/(r*6),0,1)[...,None]**2*70; s=np.clip(r-d,0,1)[...,None]; img=img*(1-s)+np.array([255,248,225])*s
    if k%8==3:
        for _ in range(260):
            x,y=int(rng.integers(w)),int(rng.integers(int(h*.6))); img[y,x]=rng.integers(150,255)
    n=int(rng.integers(4,6)); base=np.array(HILLS[k%8],float); haze=np.array(low,float)
    for i in range(n):
        u=(i+1)/n; ridge=h*(.42+.42*u)-noise(rng,w,7,2+i)*h*(.34-.2*u); m=np.clip(yy-ridge[None,:],0,1)[...,None]
        c=haze*(1-u)*.75+base*(.25+.75*u)*(1-.35*max(0,u-.6)); img=img*(1-m)+c*m
    im=Image.fromarray(np.clip(img,0,255).astype('uint8')); dr=ImageDraw.Draw(im)
    if seed%2==0:
        for _ in range(int(w/14)):
            x=rng.integers(w); H=h*rng.uniform(.05,.14); y=h*rng.uniform(.93,1.03); c=tuple(int(v*.45) for v in base)
            for j in range(3): dr.polygon([(x,y-H*(1-j*.22)),(x-H*(.16+j*.07),y-H*(.55-j*.25)),(x+H*(.16+j*.07),y-H*(.55-j*.25))],fill=c)
    return im
def city(seed,w,h):
    rng=np.random.default_rng(seed); img=np.repeat(lerp((250,150,110),(25,25,70),np.linspace(1,0,h)[:,None])[:,None,:],w,1); im=Image.fromarray(img.astype('uint8')); dr=ImageDraw.Draw(im)
    for layer,(c,lo,hi) in enumerate([((70,55,100),.35,.65),((40,34,68),.25,.5),((18,16,36),.12,.34)]):
        x=-10
        while x<w:
            bw=int(w*rng.uniform(.04,.1)); top=h-int(h*rng.uniform(lo,hi)); dr.rectangle([x,top,x+bw,h],fill=c)
            for wy in range(top+10,h,16):
                for wx in range(x+6,x+bw-8,12):
                    if rng.random()<.22+.1*layer: dr.rectangle([wx,wy,wx+5,wy+8],fill=(255,int(rng.integers(190,235)),130))
            x+=bw+int(rng.integers(0,8))
    return im
def swirl(seed,w,h):
    rng=np.random.default_rng(seed); yy,xx=np.mgrid[0:h,0:w]/min(w,h); z=np.zeros((h,w)); p=rng.random((6,4))
    for a,b,c,d in p: z+=np.sin(6*(a*xx+b*yy)+4*c+1.6*np.sin(5*(d*yy-a*xx)))
    z=(z-z.min())/(z.max()-z.min()); pal=np.array([[(38,70,83),(42,157,143),(233,196,106),(231,111,81)],[(53,42,92),(130,87,170),(240,140,160),(255,214,165)],[(16,42,67),(36,99,140),(98,182,203),(240,235,216)],[(61,20,40),(160,45,70),(235,110,75),(250,205,130)],[(22,50,40),(52,110,80),(150,185,110),(245,235,190)]][seed%5],float)
    q=z*3; return Image.fromarray(np.stack([np.interp(q,range(4),pal[:,k]) for k in range(3)],-1).astype('uint8'))
def coffee(seed,w,h):
    im=Image.new('RGB',(w,h),(168,122,86)); dr=ImageDraw.Draw(im); rng=np.random.default_rng(seed)
    for y in range(0,h,h//7): dr.rectangle([0,y,w,y+3],fill=(120,82,56))
    cx,cy,r=w*.5,h*.52,min(w,h)*.3
    dr.ellipse([cx-r*1.35+12,cy-r*1.35+18,cx+r*1.35+12,cy+r*1.35+18],fill=(105,72,50)); dr.ellipse([cx-r*1.35,cy-r*1.35,cx+r*1.35,cy+r*1.35],fill=(240,236,228)); dr.ellipse([cx-r,cy-r,cx+r,cy+r],fill=(252,250,246)); dr.ellipse([cx-r*.88,cy-r*.88,cx+r*.88,cy+r*.88],fill=(92,52,30))
    for j,c in enumerate([(205,160,115),(238,214,180)]):
        q=r*(.55-.18*j); dr.ellipse([cx-q,cy-q*.95,cx,cy+q*.1],fill=c); dr.ellipse([cx,cy-q*.95,cx+q,cy+q*.1],fill=c); dr.polygon([(cx-q*.93,cy-q*.2),(cx+q*.93,cy-q*.2),(cx,cy+q)],fill=c)
    return im.filter(ImageFilter.GaussianBlur(1))
S=[(1280,853),(1280,720),(853,1280),(1080,1080),(1280,853),(720,1280),(1280,640),(1280,960)]
pics=[land(10+i,*S[i%8],i) for i in range(8)]+[city(31,1280,800),city(32,853,1280),swirl(41,1080,1080),swirl(42,1280,720),coffee(5,1280,960),land(27,1280,720,3),swirl(47,853,1280),land(29,1280,853,5)]
for i,p in enumerate(pics): p.save(f'{OUT}/photo{i}.jpg',quality=74,optimize=True,progressive=True)
for i in range(8):
    c=swirl(60+i,320,320) if i%2 else land(80+i,320,320,i); c.save(f'{OUT}/face{i}.jpg',quality=78)
for i in range(3): swirl(90+i,400,400).save(f'{OUT}/cover{i}.jpg',quality=80)

# stickers: simple faces
def sticker(i):
    im=Image.new('RGBA',(1024,1024)); d=ImageDraw.Draw(im); c=[(255,200,60),(120,200,250),(250,140,150),(150,215,130)][i]; dk=(60,40,40)
    d.ellipse([80,100,944,964],fill=(255,255,255)); d.ellipse([110,130,914,934],fill=c)
    if i%2: d.polygon([(170,330),(200,40),(430,170)],fill=c); d.polygon([(854,330),(824,40),(594,170)],fill=c)
    for x in (360,664):
        if i==2: d.arc([x-70,400,x+70,520],180,360,fill=dk,width=30)
        else: d.ellipse([x-52,400,x+52,520],fill=dk); d.ellipse([x-6,415,x+30,451],fill=(255,255,255))
    d.chord([340,560,684,820],0,180,fill=dk); d.chord([420,680,604,810],0,180,fill=(235,90,100))
    if i==1:
        for y in (560,610): d.line([(120,y),(330,y+10)],fill=dk,width=12); d.line([(904,y),(694,y+10)],fill=dk,width=12)
    im.resize((512,512),Image.LANCZOS).save(f'{OUT}/sticker{i}.webp',quality=80)
for i in range(4): sticker(i)
# videos: frames piped to ffmpeg
import subprocess
def video(name,w,h,secs,frame,crf,fps=24,size=None):
    p=subprocess.Popen(['ffmpeg','-v','error','-y','-f','rawvideo','-pix_fmt','rgb24','-s',f'{w}x{h}','-r',str(fps),'-i','-','-i',f'{TMP}/tune.wav','-t',str(secs),'-c:v','libx264' if subprocess.run('ffmpeg -v quiet -encoders | grep -q libx264',shell=True).returncode==0 else 'libopenh264','-pix_fmt','yuv420p','-crf',str(crf),'-preset','slow','-c:a','aac','-b:a','48k','-ac','1','-movflags','+faststart',f'{OUT}/{name}.mp4'],stdin=subprocess.PIPE)
    for n in range(int(secs*fps)): p.stdin.write(np.asarray(frame(n/fps)).astype('uint8').tobytes())
    p.stdin.close(); assert p.wait()==0
def tune(path,secs,base,seed,sr=44100):
    rng=np.random.default_rng(seed); out=np.zeros(int(secs*sr)+sr); sc=[0,2,4,7,9,12,14,16]; step=.25; k=int(rng.integers(3,6))
    for i in range(int(secs/step)):
        if i%8==0: k=int(rng.integers(0,4)); 
        for off,vol,dur in [(sc[(k+[0,2,4,2,5,4,2,1][i%8])%8],.22,.9)]+([(sc[k%8]-12,.25,1.9)] if i%4==0 else []):
            f=base*2**(off/12); t=np.arange(int(dur*sr))/sr; w=(np.sin(2*np.pi*f*t)+.35*np.sin(4*np.pi*f*t)+.12*np.sin(6*np.pi*f*t))*np.exp(-3.2*t/dur)*np.minimum(1,t*200)*vol; a=int(i*step*sr); out[a:a+len(w)]+=w[:len(out)-a]
    out=out[:int(secs*sr)]; out*=np.minimum(1,np.minimum(np.arange(len(out))/sr*4,(len(out)-np.arange(len(out)))/sr)); import wave
    f=wave.open(path,'wb'); f.setnchannels(1); f.setsampwidth(2); f.setframerate(sr); f.writeframes((np.clip(out,-1,1)*32000).astype('<i2').tobytes()); f.close()
tune(f'{TMP}/tune.wav',41,220,1)
def pan(seed,w,h,k):
    layers=[]; big=np.asarray(land(seed,w*2,h,k)); return lambda t: big[:,int(t*w/14)%w:int(t*w/14)%w+w]
def waves(w,h,cols):
    yy,xx=np.mgrid[0:h,0:w]/h; a,b=np.array(cols,float)
    def f(t):
        z=(np.sin(5*xx+t*1.3)+np.sin(7*yy-t)+np.sin(4*(xx+yy)+t*.7)+3)/6; return a*(1-z[...,None])+b*z[...,None]
    return f
def ball(w,h):
    bg=np.asarray(swirl(70,w,h)).copy()
    def f(t):
        im=Image.fromarray(bg); d=ImageDraw.Draw(im); x=abs((t*.35)%2-1)*(w-90)+45; y=h-60-abs(np.sin(t*2.4))*(h*.55); d.ellipse([x-38,y-38,x+38,y+38],fill=(255,245,230)); d.ellipse([x-30,h-24,x+30,h-14],fill=(30,30,50)); return im
    return f
video('wide',960,540,40,pan(104,960,540,6),33); video('upright',540,960,12,waves(540,960,[(30,60,120),(250,190,150)]),30); video('ball',640,640,8,ball(640,640),30); video('dusk',960,540,14,pan(101,960,540,5),31); video('round',384,384,40,waves(384,384,[(120,50,110),(255,200,130)]),30)
for i,(b,s,l) in enumerate([(196,3,32),(262,8,26),(165,11,30)]):
    tune(f'{TMP}/s.wav',l,b,s); n=[('Сусід знизу','Трамвай о п’ятій'),('Paper Lanterns','Slow Morning'),('Верховина 8-bit','Стежка вгору')][i]
    subprocess.run(['ffmpeg','-v','error','-y','-i',f'{TMP}/s.wav','-i',f'{OUT}/cover{i}.jpg','-map','0','-map','1','-c:a','libmp3lame','-b:a','40k','-ac','1','-ar','24000','-c:v','copy','-id3v2_version','3','-metadata',f'artist={n[0]}','-metadata',f'title={n[1]}','-disposition:v','attached_pic',f'{OUT}/song{i}.mp3'],check=True)
for i,l in enumerate([7,19]):
    tune(f'{TMP}/s.wav',l,130+40*i,20+i); subprocess.run(['ffmpeg','-v','error','-y','-i',f'{TMP}/s.wav','-c:a','libopus','-b:a','20k',f'{OUT}/voice{i}.ogg'],check=True)
for v in ['wide','upright','ball','dusk','round']: subprocess.run(['ffmpeg','-v','error','-y','-ss','1','-i',f'{OUT}/{v}.mp4','-frames:v','1','-vf','scale=480:-2','-q:v','6',f'{OUT}/{v}_v.jpg'],check=True)

for n,p in [('tall',land(114,1200,1600,5)),('wide',land(116,1600,600,1)),('square',swirl(76,900,900)),('narrow',land(118,264,1600,6))]:
    p.save(f'{OUT}/{n}.jpg',quality=72,optimize=True)
    for suf,m in [('_m',320),('_x',800)]:
        q=p.copy(); q.thumbnail((m,m),Image.LANCZOS); q.save(f'{OUT}/{n}{suf}.jpg',quality=74,optimize=True)
import glob,os
for f in glob.glob(f'{OUT}/*.jpg'):
    b=os.path.basename(f)[:-4]
    if b.endswith(('_m','_x')) or b.startswith('face'): continue
    q=Image.open(f).convert('RGB'); q.thumbnail((40,40)); q.save(f'{OUT}/{b.removesuffix("_v")}_i.jpg' if not b.endswith('_v') else f'{OUT}/{b}_i.jpg',quality=40)
