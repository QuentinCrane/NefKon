#!/usr/bin/env python3
"""Local no-sidecar RAW validation; no SDK, network, user library writes or photo uploads.
Uses paired 0/+1 EV NX exports already created by the user. Each export is
converted to the reference ICC (not merely tagged). Target ICC stays in the
owned temporary directory. -1 has no NX target, so only response monotonicity
is reported. Output: private CSV, JSON, optional locally generated thumbnails.
"""
import argparse, csv, hashlib, json, subprocess, tempfile, time
from pathlib import Path
import numpy as np
import tifffile as tf
from PIL import Image

def sha(p):
    with p.open("rb") as f: return hashlib.file_digest(f, "sha256").hexdigest()
def read(p):
    with tf.TiffFile(p) as t:
        page=t.pages[0]
        icc=page.tags[34675].value if 34675 in page.tags else b""
        if not isinstance(icc,bytes):icc=bytes(icc)
        return page.asarray(),dict(
            width=page.imagewidth,height=page.imagelength,bits=page.bitspersample,
            orientation=page.tags["Orientation"].value if "Orientation" in page.tags else 1,
            compression=str(page.compression.name),icc=icc)
def metric(a,b):
    if a.shape!=b.shape or a.dtype!=np.uint16 or b.dtype!=np.uint16:
        raise ValueError(f"RGB16 dimensions or depth differ: {a.shape}/{a.dtype} vs {b.shape}/{b.dtype}")
    sm=0;n=0;hist=np.zeros(65536,dtype=np.int64)
    for i in range(0,a.shape[0],128):
        d=np.abs(a[i:i+128].astype(np.int32)-b[i:i+128].astype(np.int32))
        sm+=d.sum(dtype=np.int64);n+=d.size
        hist+=np.bincount(d.max(axis=2).ravel(),minlength=65536)
    hi=np.flatnonzero(hist)[-1]
    return float(sm/n),int(np.searchsorted(np.cumsum(hist),int(np.ceil(a.shape[0]*a.shape[1]*.95)))),int(hi)
def response(a0,a1,b0,b1):
    sm=0;n=0
    for i in range(0,a0.shape[0],128):
        d=(a1[i:i+128].astype(np.int32)-a0[i:i+128].astype(np.int32))-(b1[i:i+128].astype(np.int32)-b0[i:i+128].astype(np.int32))
        sm+=np.abs(d).sum(dtype=np.int64);n+=d.size
    return float(sm/n)
def thumb(a,p):
    im=Image.fromarray((a//257).astype(np.uint8));im.thumbnail((1400,1400),Image.Resampling.LANCZOS)
    im.save(p,quality=92)
def persist(path,rows):
    temp=path.with_suffix(".csv.tmp")
    with temp.open("w",newline="",encoding="utf-8-sig") as f:
        w=csv.DictWriter(f,fieldnames=list(rows[0]));w.writeheader();w.writerows(rows)
    temp.replace(path)
def main():
    par=argparse.ArgumentParser(description=__doc__)
    for v in ("lab","samples","reference","out"):par.add_argument("--"+v,type=Path,required=True)
    par.add_argument("--thumbnail",default="DSC_4405")
    par.add_argument("--prefix",choices=("PT","VI"),default="PT")
    par.add_argument("--style",type=int,choices=range(4),default=0)
    par.add_argument("--no-negative",action="store_true")
    args=par.parse_args()
    out=args.out.resolve()
    if out.exists() and (out/"matrix.csv").exists():raise FileExistsError(out/"matrix.csv")
    out.mkdir(parents=True,exist_ok=True)
    rows=[]
    # Python-owned temporary directory, generated uniquely; no operation on user folders.
    # Keep no full-size TIFFs beyond one current output, and no copies of ICCs in evidence.
    with tempfile.TemporaryDirectory(prefix="NefKon-r14-matrix-") as tmp:
        scratch=Path(tmp).resolve()
        (out/"scratch.txt").write_text(str(scratch),encoding="utf-8")
        for r0 in sorted((args.reference/(args.prefix+"-0")).glob("*.TIF")):
            name=r0.stem;src=args.samples/(name+".NEF")
            p=scratch/src.name
            import shutil
            shutil.copyfile(src,p)
            h=sha(src);assert sha(p)==h
            r1=args.reference/(args.prefix+"-1")/r0.name
            rr0,tag0=read(r0);rr1,tag1=read(r1)
            if tag0['icc']!=tag1['icc'] or not tag0['icc']:raise ValueError(f"reference ICC mismatch {name}")
            profile=scratch/"comparison.icc";profile.write_bytes(tag0['icc'])
            profile_hash=sha(profile)
            for mode in ("rust","camera"):
                means=[]
                base=None
                cases=[(0,rr0,tag0,r0),(1,rr1,tag1,r1)]
                if not args.no_negative:cases.append((-1,None,None,None))
                for ev,targ,tags,r in cases:
                    dest=scratch/(name+"-"+mode+"-"+str(ev)+".tif")
                    assert not dest.exists() and dest.parent==scratch
                    t0=time.perf_counter()
                    k=subprocess.run([str(args.lab),"render-with-profile",mode,str(p),str(ev),str(dest),str(profile),str(args.style)],capture_output=True,text=True,encoding="utf-8",errors="replace",timeout=180,check=True)
                    elapsed=time.perf_counter()-t0
                    v,meta=read(dest)
                    assert v.dtype==np.uint16 and v.ndim==3 and v.shape[-1]==3
                    if meta['icc']!=tag0['icc'] or meta['orientation']!=tag0['orientation']:raise ValueError("reference profile or orientation mismatch")
                    if ev==0:base=v
                    val=metric(v,targ) if targ is not None else (None,None,None)
                    resp=response(base,v,rr0,rr1) if ev==1 else None
                    means.append((ev,float(v.mean())))
                    if name==args.thumbnail:
                        thumb(v,out/(name+"-"+mode+"-"+str(ev)+".jpg"))
                        if ev>=0 and mode=="camera":thumb(targ,out/(name+"-NX-"+str(ev)+".jpg"))
                    row=dict(photo=name,ev=ev,mode=mode,style=args.style,reference=r.name if r else "",mae=val[0],p95_max_ch=val[1],max_delta=val[2],seconds=round(elapsed,3),width=meta["width"],height=meta["height"],bits=meta["bits"],orientation=meta["orientation"],compression=meta["compression"],reference_orientation=tag0["orientation"],reference_compression=tag0["compression"],icc_equal=meta["icc"]==tag0["icc"],icc_sha256=profile_hash,response_mae=resp,mean=float(v.mean()),raw_sha_unchanged=sha(src)==h and sha(p)==h,no_sidecar=not (scratch/"NefKon Edits"/(src.name+".toml")).exists(),engine=k.stdout.strip().replace("\n"," | "))
                    rows.append(row);persist(out/"matrix.csv",rows)
                    print(json.dumps(row,ensure_ascii=False),flush=True)
                    del v
                    dest.unlink() # exact generated file, no recursive removal from arbitrary path
                del base
                means=dict(means)
                assert means[0]<means[1] and (args.no_negative or means[-1]<means[0]),(name,mode,means)
            del rr0,rr1
            p.unlink();profile.unlink()
    res={}
    for mode in ("rust","camera"):
        for ev in (0,1):
            subset=[x for x in rows if x["mode"]==mode and x["ev"]==ev]
            res[mode+str(ev)]={k:float(np.mean([x[k] for x in subset])) for k in ("mae","p95_max_ch","max_delta","seconds")}
            if ev==1:res[mode+str(ev)]["response_mae"]=float(np.mean([x["response_mae"] for x in subset]))
    res.update(count=len(rows),all_icc_equal=all(x["icc_equal"] for x in rows),all_source_unchanged=all(x["raw_sha_unchanged"] for x in rows),all_no_sidecar=all(x["no_sidecar"] for x in rows))
    (out/"summary.json").write_text(json.dumps(res,indent=2),encoding="utf-8")
    print("ALL_MATRIX_FINISHED",len(rows),json.dumps(res),flush=True)
if __name__=="__main__":main()
