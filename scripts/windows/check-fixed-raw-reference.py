#!/usr/bin/env python3
"""Same-source, same-profile independent versus authorised local SDK RGB16 reference.
Only project samples passed explicitly, owned temporary copies and an existing
local adapter. Never fit against, transmit or distribute proprietary output.
"""
import argparse, csv, hashlib, json, os, shutil, subprocess, tempfile, time
from pathlib import Path
import numpy as np
import tifffile as tf
from PIL import Image, ImageDraw

def sha(path):
    with path.open('rb') as f: return hashlib.file_digest(f,'sha256').hexdigest()

def read(path, profile):
    with tf.TiffFile(path) as f:
        p=f.pages[0]; a=p.asarray(); icc=bytes(p.tags[34675].value)
        if icc!=profile or a.dtype!=np.uint16 or a.ndim!=3 or a.shape[-1]!=3:
            raise ValueError(f'Not exact same-profile RGB16: {path.name}')
        return a, p.tags['Orientation'].value if 'Orientation' in p.tags else 1

def lab76(rgb):
    # Standard D65 sRGB reference, sampled for a complementary Lab metric.
    v=rgb.astype(np.float64)/65535.; lin=np.where(v<=.04045,v/12.92,((v+.055)/1.055)**2.4)
    m=np.array([[.4124564,.3575761,.1804375],[.2126729,.7151522,.0721750],[.0193339,.1191920,.9503041]])
    xyz=lin@m.T/np.array([.95047,1.,1.08883]); d=6/29
    f=np.where(xyz>d**3,np.cbrt(xyz),xyz/(3*d*d)+4/29)
    return np.stack([116*f[...,1]-16,500*(f[...,0]-f[...,1]),200*(f[...,1]-f[...,2])],axis=-1)

def check_math():
    w=lab76(np.array([[[65535]*3]],dtype=np.uint16))[0,0]
    r=lab76(np.array([[[65535,0,0]]],dtype=np.uint16))[0,0]
    assert np.allclose(w,[100,0,0],atol=.01) and np.allclose(r,[53.24,80.09,67.2],atol=.02)

def errors(a,b):
    if a.shape!=b.shape: raise ValueError(f'Image geometry differs {a.shape} vs {b.shape}')
    total=0; hist=np.zeros(65536,np.int64)
    ranges={k:[0,0] for k in ('dark','mid','highlight')}
    for y in range(0,a.shape[0],128):
        p=a[y:y+128].astype(np.int32); q=b[y:y+128].astype(np.int32); d=np.abs(p-q)
        total+=int(d.sum(dtype=np.int64));hist+=np.bincount(d.max(axis=-1).ravel(),minlength=65536)
        # Luma code values in sRGB, not scene-light/subject identification.
        l=q@np.array([.2126,.7152,.0722]); mask=(l<16384,l>=49152)
        for name,sel in zip(('dark','mid','highlight'),(mask[0],~(mask[0]|mask[1]),mask[1])):
            ranges[name][0]+=int(d[sel].sum(dtype=np.int64)); ranges[name][1]+=int(sel.sum())*3
    la=lab76(a[::8,::8]); lb=lab76(b[::8,::8]); delta=np.linalg.norm(la-lb,axis=-1)
    out=dict(mae=total/a.size,p95_max_channel=int(np.searchsorted(np.cumsum(hist),np.ceil(a.shape[0]*a.shape[1]*.95))),
             max_channel=int(np.flatnonzero(hist)[-1]),sampled_deltaE76_mean=float(delta.mean()),sampled_deltaE76_p95=float(np.percentile(delta,95)))
    for name,(s,n) in ranges.items(): out[name+'_mae']=s/n if n else None
    return out

def response(a0,a1,b0,b1):
    total=0
    for y in range(0,a0.shape[0],128):
        d=(a1[y:y+128].astype(np.int32)-a0[y:y+128].astype(np.int32))-(b1[y:y+128].astype(np.int32)-b0[y:y+128].astype(np.int32))
        total+=int(np.abs(d).sum(dtype=np.int64))
    return total/a0.size

def thumb(a):
    im=Image.fromarray((a//257).astype(np.uint8));im.thumbnail((420,360),Image.Resampling.LANCZOS);return im

def write_rows(path,rows):
    with path.open('w',newline='',encoding='utf-8-sig') as f:
        w=csv.DictWriter(f,fieldnames=list(rows[0]));w.writeheader();w.writerows(rows)

def main():
    p=argparse.ArgumentParser(description=__doc__)
    for k in ('lab','worker','profile','out','scratch'):p.add_argument('--'+k,type=Path,required=True)
    p.add_argument('--sample',type=Path,action='append',required=True);p.add_argument('--only-camera',action='store_true')
    ns=p.parse_args();check_math();out=ns.out.resolve();out.mkdir(parents=True,exist_ok=True)
    if (out/'matrix.csv').exists():raise FileExistsError(out/'matrix.csv')
    if len({x.name for x in ns.sample})!=len(ns.sample):raise ValueError('Duplicate sample names')
    lab,worker,icc=ns.lab.resolve(),ns.worker.resolve(),ns.profile.resolve();profile=icc.read_bytes()
    env=os.environ.copy();env['NEFKON_EXTERNAL_RENDERER']=str(worker)
    rows=[];contact=[];modes=['camera'] if ns.only_camera else ['rust','camera']
    for src in ns.sample:
        src=src.resolve();h=sha(src)
        if src.suffix.lower()!='.nef':raise ValueError('Fixed reference set needs NEF')
        with tempfile.TemporaryDirectory(prefix='nefkon-fixed-',dir=ns.scratch.resolve()) as tmp:
            t=Path(tmp);raw=t/src.name;shutil.copyfile(src,raw);same=t/'target.icc';same.write_bytes(profile)
            # Render SDK reference at both EVs, never use it as input to the independent engine.
            def render(mode,ev):
                dst=t/f'{mode}-{ev}.tif';start=time.perf_counter();proc=subprocess.run([str(lab),'render-with-profile',mode,str(raw),str(ev),str(dst),str(same)],env=env,capture_output=True,check=True,timeout=180)
                elapsed=time.perf_counter()-start;log=proc.stdout.decode('utf8','replace').strip()
                if mode=='alternate' and 'local RGB16 worker' not in log:raise RuntimeError('Reference was not local SDK')
                if mode in modes and 'local RGB16 worker' in log:raise RuntimeError('Independent path became native')
                a,o=read(dst,profile);return a,o,elapsed,log
            b0,o0,ref0,_=render('alternate',0);b1,o1,ref1,_=render('alternate',1);assert o0==o1
            contact_row=[(src.stem,'SDK',thumb(b0))]
            for mode in modes:
                a0,oa,dt0,tag0=render(mode,0);a1,ob,dt1,tag1=render(mode,1)
                assert oa==ob==o0 and sha(raw)==sha(src)==h and not (t/'NefKon Edits').exists()
                contact_row.append((src.stem,mode,thumb(a0)))
                for ev,a,b,secs,base,tag in ((0,a0,b0,dt0,ref0,tag0),(1,a1,b1,dt1,ref1,tag1)):
                    row=dict(photo=src.stem,ev=ev,mode=mode,width=a.shape[1],height=a.shape[0],orientation=o0,icc_sha256=hashlib.sha256(profile).hexdigest(),source_sha256=h,source_unchanged=True,seconds=round(secs,3),sdk_seconds=round(base,3),response_mae=response(a0,a1,b0,b1) if ev==1 else None,**errors(a,b),engine=tag)
                    rows.append(row);write_rows(out/'matrix.csv',rows);print(json.dumps(row,ensure_ascii=False),flush=True)
                del a0,a1
            contact.append(contact_row);del b0,b1
    summary={}
    for mode in modes:
        for ev in (0,1):
            selected=[x for x in rows if x['mode']==mode and x['ev']==ev];summary[f'{mode}-{ev}']={k:float(np.mean([x[k] for x in selected])) for k in ['mae','p95_max_channel','sampled_deltaE76_mean','sampled_deltaE76_p95','seconds']}
            if ev==1:summary[f'{mode}-{ev}']['response_mae']=float(np.mean([x['response_mae'] for x in selected]))
    summary['count']=len(rows);summary['reference']='user-authorised local RGB16 adapter; not Lightroom or independently reverified NX Studio'
    (out/'summary.json').write_text(json.dumps(summary,indent=2,ensure_ascii=False),encoding='utf-8')
    sheet=Image.new('RGB',(460*len(contact[0]),(390)*len(contact)),(34,37,43));d=ImageDraw.Draw(sheet)
    for i,row in enumerate(contact):
        for j,(stem,label,im) in enumerate(row):
            x=j*460+(460-im.width)//2;y=i*390+22;sheet.paste(im,(x,y));d.text((j*460+12,i*390+5),f'{stem} / {label}',fill=(242,242,242))
    sheet.save(out/'contact-0ev.jpg',quality=91)
    print('ALL_FIXED_REFERENCE_CASES',json.dumps(summary,ensure_ascii=False),flush=True)

if __name__=='__main__':main()
