"""Generate anonymous photographic UI fixtures, not actual camera RAW samples."""
from pathlib import Path
from PIL import Image, ImageDraw
import math, sys
out=Path(sys.argv[1]);out.mkdir(parents=True,exist_ok=True)
schemes=[((28,55,91),(241,184,113),(32,79,83)),((35,46,104),(222,123,114),(41,52,98)),((12,64,70),(184,219,181),(18,80,78)),((86,61,110),(238,178,160),(62,66,111)),((38,66,102),(188,213,232),(27,61,87)),((60,66,61),(231,192,118),(68,96,66))]
for i,(start,stop,base) in enumerate(schemes,1):
 im=Image.new("RGB",(1320,880));d=ImageDraw.Draw(im)
 for y in range(880):
  t=min(1.,y/570);d.line((0,y,1320,y),fill=tuple(round(a*(1-t)+b*t) for a,b in zip(start,stop)))
 x=830-i*47;y=174+i*20;r=78
 d.ellipse((x-r,y-r,x+r,y+r),fill=(249,222,152))
 for k in range(3):
  c=tuple(max(0,min(255,b+(2-k)*22)) for b in base)
  pts=[(0,880)]
  for x2 in range(0,1321,60):
   height=490+k*88+math.sin(x2*0.009+i*.85+k*2)*70+math.cos(x2*.015+k)*33
   pts.append((x2,int(height)))
  pts.extend(((1320,880),(0,880)));d.polygon(pts,fill=c)
 d.polygon([(645,620),(812,623),(1035,880),(490,880)],fill=(210,193,155))
 for j in range(8):
  sx=95+j*170;sy=int(775+25*math.cos(j+i));d.polygon([(sx-35,sy),(sx,sy-150),(sx+40,sy)],fill=tuple(max(v-18,0) for v in base))
 d.rectangle((38,36,265,82),fill=(20,25,32));d.text((52,50),f"NEFKON DEMO {i:02d} / SYNTHETIC",fill=(245,245,245))
 p=out/f"demo-{i:02d}.jpg"
 if p.exists():raise RuntimeError(f"not overwriting {p}")
 im.save(p,quality=94)
